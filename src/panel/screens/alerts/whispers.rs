//! The notification that needs nothing done, such as a hold that's nearly
//! full: one card for all there is, in the alerts' frame, with whose hold it
//! is by their portrait. A click on it does nothing, as nothing is left to be
//! done here; pointing at it shows its cross.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{div, prelude::*, AnyElement, Div, Hsla, RenderImage, Window};

use crate::eve_data;
use crate::panel::crew::{AsteroidSays, CrystalSays, HoldSays, Whisper};
use crate::panel::kit::{icons, picture, ringed_face, thin_meter};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::Tokens;
use crate::pilots::pictures::Picture;

/// Up to so many holds have a line under theirs; more have one each.
const ROOMY: usize = 2;
/// And the most lines: a fleet's holds are full at the same time.
const MOST: usize = 5;

/// The holds of these.
fn holds(lines: &[Whisper]) -> impl Iterator<Item = &HoldSays> {
    lines.iter().filter_map(|line| match line {
        Whisper::Hold(hold) => Some(hold),
        _ => None,
    })
}

fn crystals(lines: &[Whisper]) -> impl Iterator<Item = &CrystalSays> {
    lines.iter().filter_map(|line| match line {
        Whisper::Crystal(crystal) => Some(crystal),
        _ => None,
    })
}

fn asteroids(lines: &[Whisper]) -> impl Iterator<Item = &AsteroidSays> {
    lines.iter().filter_map(|line| match line {
        Whisper::Asteroid(asteroid) => Some(asteroid),
        _ => None,
    })
}

/// Whether one has to be emptied now.
pub fn any_full(lines: &[Whisper]) -> bool {
    holds(lines).any(|hold| hold.is_full)
}

/// What it says of all the holds, if there's any.
fn title(lines: &[Whisper]) -> Option<String> {
    let all: Vec<&HoldSays> = holds(lines).collect();
    let full = all.iter().filter(|hold| hold.is_full).count();
    Some(match (all.len(), full) {
        (0, _) => return None,
        (1, _) => Whisper::Hold(all[0].clone()).says(),
        (n, 0) => format!("{n} holds are nearly full"),
        (n, full) if n == full => format!("{n} holds are full"),
        (n, 1) => format!("1 hold is full, {} nearly", n - 1),
        (n, full) => format!("{full} holds are full, {} nearly", n - full),
    })
}

/// What it says of all the crystals, if there's any.
fn broken_title(lines: &[Whisper]) -> Option<String> {
    let all = lines.iter().filter(|l| matches!(l, Whisper::Crystal(_)));
    counted(all, "mining crystals are destroyed")
}

/// And of all the asteroids: several characters may have been on the same.
fn depleted_title(lines: &[Whisper]) -> Option<String> {
    let all: HashSet<u64> = asteroids(lines).map(|a| a.asteroid).collect();
    Some(match (all.len(), &miners(lines)[..]) {
        (0, _) => return None,
        (1, [one]) => Whisper::Asteroid((*one).clone()).says(),
        (1, _) => "An asteroid is depleted".into(),
        (n, _) => format!("{n} asteroids are depleted"),
    })
}

/// Who was on the asteroids, each once.
fn miners(lines: &[Whisper]) -> Vec<&AsteroidSays> {
    let mut all: Vec<&AsteroidSays> = Vec::new();
    for a in asteroids(lines) {
        if !all.iter().any(|b| b.who == a.who) {
            all.push(a);
        }
    }
    all
}

/// One more was on an asteroid: a line for them, if the card still has one of
/// it. Whether there's another line now.
pub fn join(lines: &mut Vec<Whisper>, new: &AsteroidSays) -> bool {
    let same = asteroids(lines).filter(|a| a.asteroid == new.asteroid);
    let who: Vec<&String> = same.map(|a| &a.who).collect();
    if who.is_empty() || who.contains(&&new.who) {
        return false;
    }
    lines.push(Whisper::Asteroid(new.clone()));
    true
}

/// What the only one says, or how many there are.
fn counted<'a>(mut all: impl Iterator<Item = &'a Whisper>, many: &str) -> Option<String> {
    match (all.next()?, all.count()) {
        (one, 0) => Some(one.says()),
        (_, n) => Some(format!("{} {many}", n + 1)),
    }
}

/// All of it in words, for the screen reader and the desktop.
pub fn in_words(lines: &[Whisper]) -> Vec<String> {
    let rest = lines.iter().filter(|l| !matches!(l, Whisper::Asteroid(_)));
    let mut says: Vec<String> = rest.map(Whisper::says).collect();
    if let Some(title) = depleted_title(lines) {
        let miners = miners(lines);
        let named = miners.iter().all(|a| title.contains(&a.who));
        says.push(title);
        if !named {
            says.extend(miners.iter().map(|a| a.who.clone()));
        }
    }
    says
}

/// Its pictures, if the map's options want any.
struct Pictures<'a> {
    shared: &'a Shared,
    wanted: bool,
    side: u32,
}

impl Pictures<'_> {
    fn there(&self, picture: Picture, cx: &gpui::App) -> Option<Arc<RenderImage>> {
        match self.shared.pilots.read(cx).drawn(picture, self.side) {
            Drawn::There(there) if self.wanted => Some(there),
            _ => None,
        }
    }

    fn face(&self, hold: &HoldSays, cx: &gpui::App) -> Option<Arc<RenderImage>> {
        let id = self.shared.crew.read(cx).id_of(&hold.who)?;
        self.there(Picture::Pilot(id), cx)
    }

    /// Ask for those that aren't there yet.
    fn look_up(&self, lines: &[Whisper], cx: &mut gpui::App) {
        if !self.wanted {
            return;
        }
        let crew = self.shared.crew.read(cx);
        let mut all = Vec::new();
        for c in crystals(lines) {
            all.extend(crew.id_of(&c.who).map(Picture::Pilot));
            all.extend(c.id.map(Picture::Item));
        }
        for a in asteroids(lines) {
            all.extend(crew.id_of(&a.who).map(Picture::Pilot));
        }
        for hold in holds(lines) {
            let who = crew.id_of(&hold.who).map(Picture::Pilot);
            let ore = hold.mostly.as_ref().map(|(id, _)| Picture::Ore(*id));
            all.extend(who);
            all.extend(hold.ship.map(Picture::Item));
            all.extend(ore);
        }
        let mut all: Vec<_> = all.into_iter().map(|p| (p, self.side)).collect();
        all.sort_by_key(|(picture, _)| format!("{picture:?}"));
        all.dedup();
        let viewer = Viewer::NotificationHolds;
        if let Some(missing) = self.shared.pilots.read(cx).missing_pictures(viewer, all) {
            let pilots = self.shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(viewer, cx);
                    p.want(viewer, missing, cx);
                })
            });
        }
    }
}

/// A line of the card, as high as the alerts'.
fn line() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S4)
        .h(size::POPUP_ROW)
        .px(size::S8)
}

fn ink(hold: &HoldSays, t: &Tokens) -> Hsla {
    color(if hold.is_full { t.act_on } else { t.primary })
}

/// What's in the card, after the bar at its left.
pub fn content(
    lines: &[Whisper],
    shared: &Shared,
    t: &Tokens,
    window: &Window,
    cx: &mut gpui::App,
) -> Div {
    let side = f32::from(size::POPUP_PICTURE) * window.scale_factor();
    let pictures = Pictures {
        shared,
        wanted: shared.config(cx).map.pictures,
        side: side.round() as u32,
    };
    pictures.look_up(lines, cx);
    let strong = |says: String| {
        line()
            // Clear of the cross.
            .pr(size::S4 + size::POPUP_CLOSE + size::S4)
            .text_color(color(t.text_strong))
            .child(div().min_w_0().truncate().child(says))
            .into_any_element()
    };
    let said = lines.iter().filter_map(|line| match line {
        Whisper::Says(says) => Some(strong(says.clone())),
        _ => None,
    });
    let more = |count: usize| {
        (count > MOST + 1).then(|| {
            let more = line().text_color(color(t.text_secondary));
            more.child(format!("+{} more", count - MOST))
        })
    };
    let shown = |count: usize| match count > MOST + 1 {
        true => MOST,
        false => MOST + 1,
    };
    let broken = crystals(lines).count();
    let broken_rows: Vec<AnyElement> = crystals(lines)
        .take(shown(broken))
        .flat_map(|c| destroyed(c, broken > 1, &pictures, t, cx))
        .collect();
    let depleted_title = depleted_title(lines);
    let miners = miners(lines);
    let gone = miners.len();
    // Two asteroids of the same pilot: the title has no name.
    let has_name = |a: &AsteroidSays| {
        let alone = Whisper::Asteroid(a.clone()).says();
        depleted_title.as_ref() == Some(&alone)
    };
    let gone_rows: Vec<AnyElement> = (miners.iter().take(shown(gone)))
        .map(|a| depleted(a, !has_name(a), &pictures, t, cx))
        .collect();
    let count = holds(lines).count();
    let rows = holds(lines).take(shown(count));
    let rows: Vec<AnyElement> = rows
        .flat_map(|hold| match count <= ROOMY {
            true => roomy(hold, count > 1, &pictures, t, cx),
            false => vec![short(hold, &pictures, t, cx)],
        })
        .collect();
    let has_rows = !rows.is_empty();
    let rule = || div().h(size::LINE).flex_none().bg(color(t.divider));
    div()
        .relative()
        .flex()
        .flex_col()
        .pl(size::S2)
        .py(size::S4)
        .text_size(text::DETAIL)
        .text_color(color(t.text))
        .children(said)
        .children(title(lines).map(strong))
        .when(has_rows, |d| d.child(rule().mb(size::S4)))
        .children(rows)
        .children(more(count))
        .children(broken_title(lines).map(strong))
        .when(broken > 0, |d| d.child(rule().mb(size::S4)))
        .children(broken_rows)
        .children(more(broken))
        .children(depleted_title.map(strong))
        .when(gone > 0, |d| d.child(rule().mb(size::S4)))
        .children(gone_rows)
        .children(more(gone))
}

/// Who mined it to its end, and with which module.
fn depleted(
    a: &AsteroidSays,
    named: bool,
    pictures: &Pictures,
    t: &Tokens,
    cx: &gpui::App,
) -> AnyElement {
    let module = module(&a.module, t);
    let who = miner(&a.who, named, pictures, t, cx);
    who.child(module.when(named, |d| d.ml_auto()))
        .into_any_element()
}

/// Their portrait, and their name if the title hasn't it.
fn miner(who: &str, named: bool, pictures: &Pictures, t: &Tokens, cx: &gpui::App) -> Div {
    let id = pictures.shared.crew.read(cx).id_of(who);
    let face = id.and_then(|id| pictures.there(Picture::Pilot(id), cx));
    let face = ringed_face(face, color(t.primary), *t);
    line().child(face).children(named.then(|| {
        div()
            .min_w_0()
            .truncate()
            .text_color(color(t.text_strong))
            .child(who.to_string())
    }))
}

fn module(name: &str, t: &Tokens) -> Div {
    div()
        // It's cut off before the pilot's name.
        .flex_shrink(100.)
        .min_w_0()
        .truncate()
        .text_color(color(t.text_secondary))
        .child(name.to_string())
}

/// Whose, which crystal, and under it which module.
fn destroyed(
    c: &CrystalSays,
    named: bool,
    pictures: &Pictures,
    t: &Tokens,
    cx: &gpui::App,
) -> [AnyElement; 2] {
    let ink = color(t.text_secondary);
    let seen = picture(
        c.id.and_then(|id| pictures.there(Picture::Item(id), cx)),
        size::POPUP_PICTURE,
        icons::MINING,
        ink,
    );
    // The title says what it is.
    let crystal = c.crystal.replace(" Mining Crystal", "");
    let first = miner(&c.who, named, pictures, t, cx);
    let what = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(size::S4)
        .child(seen)
        .child(div().min_w_0().truncate().child(crystal));
    let under = |d: Div| {
        line()
            .h(size::POPUP_TAG)
            .pl(size::S8 + size::ROW_PICTURE + size::S4)
            .child(d)
    };
    let module = module(&c.module, t);
    match named {
        true => [
            first.child(module.ml_auto()).into_any_element(),
            under(what).mb(size::S4).into_any_element(),
        ],
        false => [
            first.child(what).into_any_element(),
            under(module).into_any_element(),
        ],
    }
}

/// Their portrait, their name if the title hasn't it, and what they fly.
fn who(hold: &HoldSays, named: bool, pictures: &Pictures, t: &Tokens, cx: &gpui::App) -> Div {
    let face = ringed_face(pictures.face(hold, cx), ink(hold, t), *t);
    let ship = hold.ship.and_then(|id| eve_data::types().get(id));
    let ship = ship.map(|ship| {
        let there = pictures.there(Picture::Item(ship.id), cx);
        let seen = pictures.wanted.then(|| {
            let ink = color(t.text_secondary);
            picture(there, size::POPUP_PICTURE, icons::ship(), ink)
        });
        div()
            .flex()
            // It's cut off before the pilot's name.
            .flex_shrink(100.)
            .min_w_0()
            .items_center()
            .gap(size::S4)
            // Apart from the name.
            .when(named, |d| d.pl(size::S4))
            .children(seen)
            .child(div().min_w_0().truncate().child(ship.name.clone()))
    });
    let name = div()
        .min_w_0()
        .truncate()
        .text_color(color(t.text_strong))
        .child(hold.who.clone());
    line()
        .child(face)
        .children((named || ship.is_none()).then_some(name))
        .children(ship)
}

/// Who, what they fly and what's in it, and under that how full it is.
fn roomy(
    hold: &HoldSays,
    named: bool,
    pictures: &Pictures,
    t: &Tokens,
    cx: &gpui::App,
) -> Vec<AnyElement> {
    let ore = hold.mostly.as_ref().map(|(id, name)| {
        let there = pictures.there(Picture::Ore(*id), cx);
        let seen = there.map(|there| {
            let ink = color(t.text_secondary);
            picture(Some(there), size::POPUP_PICTURE, icons::MINING, ink)
        });
        div()
            .flex()
            .flex_shrink(100.)
            .min_w_0()
            .items_center()
            .gap(size::S4)
            .ml_auto()
            .pl(size::S8)
            .text_color(color(t.text_secondary))
            .children(seen)
            .child(div().min_w_0().truncate().child(name.clone()))
    });
    let head = who(hold, named, pictures, t, cx).children(ore);
    let how = hold.full.as_ref().map(|(percent, room)| {
        line()
            .h(size::POPUP_TAG)
            .gap(size::S8)
            // Level with the words, after the portrait.
            .pl(size::S8 + size::ROW_PICTURE + size::S4)
            .child(thin_meter(*percent as f32 / 100., ink(hold, t), *t))
            .child(share(*percent, hold, t))
            .child(
                div()
                    .flex_none()
                    .text_color(color(t.text_secondary))
                    .child(room.clone()),
            )
            .into_any_element()
    });
    std::iter::once(head.into_any_element())
        .chain(how)
        .collect()
}

/// One of many, in a line.
fn short(hold: &HoldSays, pictures: &Pictures, t: &Tokens, cx: &gpui::App) -> AnyElement {
    let how = hold.full.as_ref().map(|(percent, _)| {
        let meter = thin_meter(*percent as f32 / 100., ink(hold, t), *t);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S8)
            .ml_auto()
            .pl(size::S8)
            .child(div().flex().w(size::HOLD_METER).child(meter))
            .child(share(*percent, hold, t))
    });
    let who = who(hold, true, pictures, t, cx);
    who.children(how).into_any_element()
}

/// "76%", as wide as any.
fn share(percent: u32, hold: &HoldSays, t: &Tokens) -> Div {
    let ink = match hold.is_full {
        true => color(t.act_on),
        false => color(t.text_strong),
    };
    div()
        .flex_none()
        .w(size::HOLD_SHARE)
        .text_right()
        .text_color(ink)
        .child(format!("{percent}%"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold(who: &str, is_full: bool) -> Whisper {
        Whisper::Hold(HoldSays {
            who: who.into(),
            ship: None,
            full: None,
            is_full,
            mostly: None,
            sample: false,
        })
    }

    #[test]
    fn asteroids_are_counted_apart_from_the_rest() {
        let says = |who: &str, asteroid: u64| AsteroidSays {
            who: who.into(),
            module: "Miner II".into(),
            asteroid,
            sample: false,
        };
        let title = |lines: &[Whisper]| depleted_title(lines).unwrap();
        let mut lines = vec![Whisper::Asteroid(says("Ana Prime", 1)), hold("Cyd", true)];
        assert_eq!(title(&lines), "Ana Prime depleted an asteroid");
        assert!(!join(&mut lines, &says("Ana Prime", 1)), "her other module");
        assert!(!join(&mut lines, &says("Ben Holt", 2)), "not on the card");
        assert_eq!(lines.len(), 2);
        // Two of them on the same one.
        assert!(join(&mut lines, &says("Ben Holt", 1)));
        assert!(!join(&mut lines, &says("Ben Holt", 1)));
        assert_eq!(title(&lines), "An asteroid is depleted");
        let words = [
            "Cyd's hold is full",
            "An asteroid is depleted",
            "Ana Prime",
            "Ben Holt",
        ];
        assert_eq!(in_words(&lines), words);
        // And on another, each with one line.
        lines.push(Whisper::Asteroid(says("Ana Prime", 2)));
        assert!(join(&mut lines, &says("Ben Holt", 2)));
        assert_eq!(title(&lines), "2 asteroids are depleted");
        assert_eq!(miners(&lines).len(), 2);
        assert!(broken_title(&lines).is_none());
        // A card that's gone stays so.
        assert!(!join(&mut Vec::new(), &says("Ana Prime", 2)));
    }

    #[test]
    fn what_it_says_of_all_holds() {
        let title = |lines: &[Whisper]| title(lines).unwrap_or_default();
        let [near, full] = [hold("Ana Prime", false), hold("Ben Holt", true)];
        assert_eq!(title(&[]), "");
        assert_eq!(
            title(std::slice::from_ref(&near)),
            "Ana Prime's hold is nearly full"
        );
        assert_eq!(
            title(std::slice::from_ref(&full)),
            "Ben Holt's hold is full"
        );
        assert_eq!(
            title(&[near.clone(), hold("Cyd", false)]),
            "2 holds are nearly full"
        );
        assert_eq!(
            title(&[full.clone(), hold("Cyd", true)]),
            "2 holds are full"
        );
        let both = [near, full, Whisper::Says("Time to compress".into())];
        assert_eq!(title(&both), "1 hold is full, 1 nearly");
        assert!(any_full(&both));
        assert_eq!(
            in_words(&both).join(", "),
            "Ana Prime's hold is nearly full, Ben Holt's hold is full, Time to compress"
        );
        // A newer one of the same pilot takes the place of theirs.
        assert!(both[0].is_of(&hold("Ana Prime", true)));
        assert!(!both[0].is_of(&both[1]));
    }
}
