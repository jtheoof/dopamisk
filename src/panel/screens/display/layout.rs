//! The preview layout, behind its canvas: which preview goes where, who shares
//! a place with whom, and the cycle order that goes by it.
//!
//! The spots are those the previews themselves have
//! (`preview_positions::shared`): a drag here moves them at once. They're
//! saved when it ends, and each change can be taken back.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, RenderImage, Subscription};

use crate::config::Config;
use crate::eve_settings::accounts::Accounts;
use crate::fleet::{self, Mark, Role};
use crate::live_tiles::{self, Tiles};
use crate::panel::layer;
use crate::panel::screens::eve_settings::files::{Files, Owner, Who};
use crate::panel::screens::Shared;
use crate::preview_layout::{self, put, Group, Guides, Monitor, Place, Rect, Spot, Spots};
use crate::preview_positions::{self, PreviewPositions};

/// How often the live pictures, and what changed in the game, are looked at.
const LOOK: Duration = Duration::from_millis(100);
/// A size that's still changing isn't saved.
const SETTLED: Duration = Duration::from_millis(400);
/// Changes that can be taken back, at most.
const STEPS: usize = 100;

/// What can be changed here, as it was.
#[derive(Clone, PartialEq)]
struct Was {
    spots: Spots,
    follows: Option<bool>,
    /// The order of one's own.
    order: Vec<String>,
    size: (u32, u32),
}

struct Step {
    before: Was,
    /// Whose spots it changed.
    moved: Vec<String>,
    /// Those after each other with the same are one: a slider's, or the arrow
    /// keys' for one preview.
    run: Option<String>,
}

/// What part of the desktop the canvas shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lens {
    /// All of the monitors with previews.
    Whole,
    /// Where the previews are.
    Fit,
    /// What was zoomed or moved to.
    Free(Rect),
}

/// The previews being dragged.
pub struct Held {
    pub group: Group,
    /// Where its corner is.
    pub at: Spot,
    /// From its corner to the pointer, on the desktop.
    grip: Spot,
    /// The monitor they stay on, if they have to and it's one.
    bound: Option<Rect>,
    /// The monitor they're on, whose middle is shown.
    pub on: Option<Rect>,
    before: Was,
    pub guides: Guides,
    /// The place of alts it would share.
    pub onto: Option<Spot>,
    /// What the canvas showed when it began: it stays so.
    pub area: Rect,
}

impl Held {
    pub fn has(&self, place: &Place) -> bool {
        place.who.iter().any(|n| self.group.has(n))
    }
}

pub struct Layout {
    shared: Shared,
    pub files: Entity<Files>,
    accounts: Accounts,
    /// The one of `files` that `accounts` was read at.
    revision: u64,
    /// One of each place that's picked.
    pub picked: Vec<String>,
    steps: Vec<Step>,
    pub held: Option<Held>,
    pub snap: bool,
    pub lens: Lens,
    tiles: Option<Arc<Tiles>>,
    /// They were asked for, and whether they come.
    asked: bool,
    pub pictures: HashMap<String, Arc<RenderImage>>,
    /// Who has a client running.
    pub running: Vec<String>,
    /// Who commands a fleet, wing or squad.
    roles: BTreeMap<String, Role>,
    pub monitors: Vec<Monitor>,
    /// The spots when they were last looked at.
    seen: Spots,
    visible: bool,
    /// Its canvas is: it may be scrolled out of view.
    in_view: bool,
    /// A link led to the cycle order, which wasn't scrolled to yet.
    pub led: bool,
    looking: bool,
    /// Counts the changes of the size, to save the last.
    sizes: u64,
    _subs: Vec<Subscription>,
}

fn positions<R>(f: impl FnOnce(&mut PreviewPositions) -> R) -> R {
    let shared = preview_positions::shared();
    let mut positions = shared.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut positions)
}

impl Layout {
    pub fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let files = cx.new(|_| Files::of_everyone(shared));
        let subs = vec![
            cx.observe(&files, |this: &mut Self, _, cx| this.follow(cx)),
            cx.observe(&shared.store, |_, _, cx| cx.notify()),
            cx.observe(&layer::screens(cx), |this, _, cx| this.look(cx)),
        ];
        Layout {
            accounts: shared.accounts(cx).unwrap_or_default(),
            shared: shared.clone(),
            files,
            revision: 0,
            picked: Vec::new(),
            steps: Vec::new(),
            held: None,
            snap: true,
            lens: Lens::Whole,
            tiles: None,
            asked: false,
            pictures: HashMap::new(),
            running: Vec::new(),
            roles: BTreeMap::new(),
            monitors: Vec::new(),
            seen: Spots::new(),
            visible: false,
            in_view: false,
            led: false,
            looking: false,
            sizes: 0,
            _subs: subs,
        }
    }

    pub fn shown(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.files.update(cx, |f, cx| f.shown(visible, cx));
        if visible {
            let c = self.shared.config(cx).clone();
            positions(|p| {
                p.refresh();
                p.settle(&c.characters, c.preview_height, &self.accounts);
            });
            self.look(cx);
            self.keep_looking(cx);
        } else {
            self.cancel(cx);
            // Nobody looks: nothing is taken.
            self.tiles = None;
            self.asked = false;
            for (_, old) in self.pictures.drain() {
                cx.drop_image(old, None);
            }
        }
        cx.notify();
    }

    /// The list of characters was read again.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let revision = self.files.read(cx).revision;
        if self.revision != revision {
            self.revision = revision;
            self.accounts = self.shared.accounts(cx).unwrap_or_default();
        }
        cx.notify();
    }

    fn keep_looking(&mut self, cx: &mut Context<Self>) {
        if self.looking {
            return;
        }
        self.looking = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LOOK).await;
            let go_on = this.update(cx, |s, cx| {
                if s.visible {
                    s.look(cx);
                }
                s.looking = s.visible;
                s.looking
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// Take in what the previews and the clients did since the last time.
    fn look(&mut self, cx: &mut Context<Self>) {
        let (mut monitors, mut running) = match self.shared.live.lock() {
            Ok(live) => (live.monitors.clone(), live.running.clone()),
            Err(_) => return,
        };
        // Without a daemon, where the desktop's are the previews' too.
        if monitors.is_empty() && crate::preview_wayland::should_use() {
            monitors = layer::screens(cx).read(cx).monitors();
        }
        let mut changed = false;
        if let Some(tiles) = &self.tiles {
            let (seen, new) = tiles.collect();
            for name in seen {
                if !running.contains(&name) {
                    running.push(name);
                }
            }
            for (name, picture) in new {
                let picture = Arc::new(RenderImage::new([image::Frame::new(picture)]));
                if let Some(old) = self.pictures.insert(name, picture) {
                    cx.drop_image(old, None);
                }
                changed = true;
            }
        }
        running.sort();
        let gone: Vec<String> = (self.pictures.keys())
            .filter(|n| !running.contains(n))
            .cloned()
            .collect();
        for name in gone {
            if let Some(old) = self.pictures.remove(&name) {
                cx.drop_image(old, None);
            }
        }
        let spots = positions(|p| {
            // What's held isn't in the file yet.
            if self.held.is_none() {
                p.refresh();
            }
            p.positions.clone()
        });
        let roles = fleet::roles();
        changed |= roles != self.roles;
        self.roles = roles;
        changed |= monitors != self.monitors || running != self.running || spots != self.seen;
        (self.monitors, self.running, self.seen) = (monitors, running, spots);
        if changed {
            cx.notify();
        }
    }

    /// How wide the tiles are, in the screen's pixels: their pictures are taken
    /// as big, from the first time that's asked for.
    pub fn want_pictures(&mut self, width: u32) {
        if self.visible && self.in_view && !self.asked {
            self.asked = true;
            match live_tiles::watch() {
                Ok(tiles) => self.tiles = Some(tiles),
                Err(e) => println!("Preview layout: no live tiles here: {e:#}"),
            }
        }
        if let Some(tiles) = &self.tiles {
            tiles.set_width(if self.in_view { width } else { 0 });
        }
    }

    /// Whether the canvas is in view: no pictures are taken else.
    pub fn in_view(&mut self, is: bool, cx: &mut Context<Self>) {
        if self.in_view == is {
            return;
        }
        self.in_view = is;
        if let Some(tiles) = self.tiles.as_ref().filter(|_| !is) {
            tiles.set_width(0);
        }
        cx.notify();
    }

    /// The mark that the character's preview has.
    pub fn mark(&self, name: &str, cx: &App) -> Option<Mark> {
        let ink = self.shared.config(cx).commander_mark()?;
        let role = *self.roles.get(name)?;
        Some(Mark { role, ink })
    }

    pub fn size(&self, cx: &App) -> (i32, i32) {
        let c = self.shared.config(cx);
        (c.preview_width as i32, c.preview_height as i32)
    }

    /// Who may have a preview: those in the cycle order, those running, those
    /// that have a place, and the others of their accounts.
    fn people(&self, cx: &App) -> Vec<String> {
        let files = self.files.read(cx).owners(Who::Character);
        let is_there = |n: &str| files.iter().any(|o| o.name.eq_ignore_ascii_case(n));
        let mut placed: Vec<&String> = self.seen.keys().filter(|n| is_there(n)).collect();
        placed.sort();
        let cycled = self.shared.config(cx).characters.iter();
        let mut people: Vec<String> = Vec::new();
        let mut add = |name: &String| {
            if !people.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                people.push(name.clone());
            }
        };
        for name in cycled.chain(&self.running).chain(placed) {
            add(name);
            if let Some(account) = self.accounts.of(name) {
                account.characters.iter().for_each(&mut add);
            }
        }
        people
    }

    /// The places there are, and those who have none yet.
    pub fn places(&self, cx: &App) -> (Vec<Place>, Vec<String>) {
        self.places_of(&self.people(cx), cx)
    }

    fn places_of(&self, people: &[String], cx: &App) -> (Vec<Place>, Vec<String>) {
        let mut spots = self.seen.clone();
        // As the previews are kept on the monitor they're all on.
        let (size, all) = (self.size(cx), self.chosen(cx));
        for at in spots.values_mut() {
            let of = monitor_rect(&self.monitors, *at, size);
            *at = match (all, of) {
                (Some(all), Some(of)) if all != of => {
                    all.keep((all.x + at.0 - of.x, all.y + at.1 - of.y), size)
                }
                (_, Some(of)) => of.keep(*at, size),
                _ => *at,
            };
        }
        preview_layout::places(people, &spots, &self.accounts)
    }

    /// The monitor all previews are on, if one is chosen and they go by it:
    /// only those on Wayland do, and they say which there are to choose from.
    fn chosen(&self, cx: &App) -> Option<Rect> {
        let live = &self.shared.live;
        if live.lock().map_or(true, |l| l.outputs.is_empty()) {
            return None;
        }
        let name = self.shared.config(cx).preview_output.as_ref()?;
        let monitor = self.monitors.iter().find(|m| m.name == *name)?;
        Some(monitor.rect)
    }

    /// The monitors to draw: those with a preview, or else the first.
    pub fn drawn(&self, places: &[Place], cx: &App) -> Vec<Monitor> {
        let size = self.size(cx);
        let mut on: Vec<Rect> = (places.iter())
            .filter_map(|p| monitor_rect(&self.monitors, p.at, size))
            .collect();
        on.extend(self.chosen(cx));
        if on.is_empty() {
            on.extend(self.monitors.first().map(|m| m.rect));
        }
        let drawn = self.monitors.iter().filter(|m| on.contains(&m.rect));
        drawn.cloned().collect()
    }

    /// The order Forward and Backward go in.
    pub fn order(&self, cx: &App) -> Vec<String> {
        let c = self.shared.config(cx);
        positions(|p| p.cycle_order(&c.characters, c.preview_height, &self.accounts))
    }

    pub fn follows(&self) -> bool {
        positions(|p| p.cycle_by_layout == Some(true))
    }

    /// The account's name, for what's on a place.
    pub fn account_of(&self, place: &Place) -> Option<String> {
        let account = self.accounts.get(place.account?)?;
        (!account.name.is_empty()).then(|| account.name.clone())
    }

    pub fn owner<'a>(&self, name: &str, cx: &'a App) -> Option<&'a Owner> {
        let mut all = self.files.read(cx).owners(Who::Character).iter();
        all.find(|o| o.name.eq_ignore_ascii_case(name))
    }

    /// Who a place shows: whoever runs, or else the main, or else the first.
    pub fn face<'a>(&self, place: &'a Place, cx: &App) -> &'a String {
        let main = self.shared.config(cx).main_character.as_ref();
        let find = |is: &dyn Fn(&String) -> bool| place.who.iter().find(|n| is(n));
        find(&|n| self.running.contains(n))
            .or_else(|| find(&|n| Some(n) == main))
            .unwrap_or(&place.who[0])
    }

    pub fn is_picked(&self, place: &Place) -> bool {
        self.picked.iter().any(|n| place.has(n))
    }

    pub fn picked_places(&self, cx: &App) -> Vec<Place> {
        let mut places = self.places(cx).0;
        places.retain(|p| self.is_picked(p));
        places
    }

    /// The place picked, if it's the only one.
    pub fn picked_place(&self, cx: &App) -> Option<Place> {
        let mut picked = self.picked_places(cx);
        picked.pop().filter(|_| picked.is_empty())
    }

    /// The box around all that's picked.
    pub fn picked_box(&self, cx: &App) -> Option<Rect> {
        let size = self.size(cx);
        let picked = self.picked_places(cx).into_iter();
        let tiles = picked.map(|p| Rect::new(p.at, size));
        tiles.reduce(|a, b| a.with(&b))
    }

    /// The first of the places picked that the desktop's point `at` is on.
    pub fn picked_at(&self, at: Spot, cx: &App) -> Option<Place> {
        let size = self.size(cx);
        let mut picked = self.picked_places(cx).into_iter();
        picked.find(|p| Rect::new(p.at, size).contains(at.0, at.1))
    }

    pub fn pick(&mut self, who: Vec<String>, cx: &mut Context<Self>) {
        if self.picked != who {
            self.picked = who;
            cx.notify();
        }
    }

    /// Pick the place of `name` too, or no more. Whether it's picked now.
    pub fn toggle(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let places = self.places(cx).0;
        let Some(place) = places.iter().find(|p| p.has(name)) else {
            return false;
        };
        let was = self.is_picked(place);
        self.picked.retain(|n| !place.has(n));
        if !was {
            self.picked.push(name.to_string());
        }
        cx.notify();
        !was
    }

    pub fn pick_all(&mut self, cx: &mut Context<Self>) {
        let places = self.places(cx).0;
        self.pick(places.iter().map(|p| p.who[0].clone()).collect(), cx);
    }

    /// Pick those of `others`, and all that `band` touches.
    pub fn pick_in(&mut self, band: Rect, others: &[String], cx: &mut Context<Self>) {
        let size = self.size(cx);
        let places = self.places(cx).0.into_iter();
        let picked = places
            .filter(|p| others.iter().any(|n| p.has(n)) || Rect::new(p.at, size).overlaps(&band));
        self.pick(picked.map(|p| p.who[0].clone()).collect(), cx);
    }

    /// Pick the next of the places that are over each other at `at`.
    pub fn pick_next(&mut self, at: Spot, cx: &mut Context<Self>) {
        let size = self.size(cx);
        let mut there = self.places(cx).0;
        there.retain(|p| Rect::new(p.at, size).contains(at.0, at.1));
        let now = there.iter().position(|p| self.is_picked(p));
        if let Some(now) = now.filter(|_| there.len() > 1) {
            let next = &there[(now + 1) % there.len()];
            self.pick(vec![next.who[0].clone()], cx);
        }
    }

    // ---- changes ----------------------------------------------------------

    fn now(&self, cx: &App) -> Was {
        let c = self.shared.config(cx);
        let (spots, follows) = positions(|p| (p.positions.clone(), p.cycle_by_layout));
        Was {
            spots,
            follows,
            order: c.characters.clone(),
            size: (c.preview_width, c.preview_height),
        }
    }

    /// Keep how it was `before`, if it's another way now.
    fn keep(&mut self, before: Was, run: Option<String>, cx: &mut Context<Self>) {
        let now = self.now(cx);
        self.seen = now.spots.clone();
        cx.notify();
        if now == before {
            return;
        }
        let all = before.spots.keys().chain(now.spots.keys());
        let mut moved: Vec<String> = all
            .filter(|n| before.spots.get(*n) != now.spots.get(*n))
            .cloned()
            .collect();
        moved.sort();
        moved.dedup();
        if let Some(last) = self
            .steps
            .last_mut()
            .filter(|s| run.is_some() && s.run == run)
        {
            last.moved.extend(moved);
            return;
        }
        self.steps.push(Step { before, moved, run });
        if self.steps.len() > STEPS {
            self.steps.remove(0);
        }
    }

    /// Change the spots, on the previews at once and in the file.
    fn change(&mut self, f: impl FnOnce(&mut Spots, &Accounts), cx: &mut Context<Self>) {
        let before = self.now(cx);
        self.write(f);
        self.keep(before, None, cx);
    }

    fn write(&self, f: impl FnOnce(&mut Spots, &Accounts)) {
        positions(|p| {
            f(&mut p.positions, &self.accounts);
            p.save();
        });
        preview_positions::changed();
    }

    pub fn can_undo(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        let Some(step) = self.steps.pop() else {
            return;
        };
        let now = self.now(cx);
        let Was {
            mut spots,
            follows,
            order,
            size,
        } = step.before;
        positions(|p| {
            for name in step.moved {
                match spots.remove(&name) {
                    Some(at) => p.positions.insert(name, at),
                    None => p.positions.remove(&name),
                };
            }
            p.cycle_by_layout = follows;
            p.save();
            self.seen = p.positions.clone();
        });
        if now.order != order {
            // Whoever was added or removed since stays so.
            self.shared.edit(cx, move |c| arrange(c, &order));
        }
        if now.size != size {
            self.shared
                .live(|l| (l.preview_width, l.preview_height) = size);
            (self.shared).edit(cx, move |c| (c.preview_width, c.preview_height) = size);
        }
        preview_positions::changed();
        cx.notify();
    }

    /// The previews were `from` as big: those side by side stay so. The size
    /// is in the config already.
    pub fn resized(&mut self, from: (u32, u32), cx: &mut Context<Self>) {
        let mut before = self.now(cx);
        let to = before.size;
        before.size = from;
        if from == to {
            return;
        }
        let whole = |(w, h): (u32, u32)| (w as i32, h as i32);
        positions(|p| {
            let now = preview_layout::resized(&p.positions, whole(from), whole(to), &self.monitors);
            p.positions = now;
        });
        preview_positions::changed();
        self.keep(before, Some("size".into()), cx);
        self.sizes += 1;
        let last = self.sizes;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = this.update(cx, |s, _| {
                if s.sizes == last {
                    positions(|p| p.save());
                }
            });
        })
        .detach();
    }

    pub fn set_follows(&mut self, follows: bool, cx: &mut Context<Self>) {
        let before = self.now(cx);
        positions(|p| {
            p.cycle_by_layout = Some(follows);
            p.save();
        });
        self.keep(before, None, cx);
    }

    /// Put those of `who` before those of `next` in one's own order, or last.
    pub fn reorder(&mut self, who: Vec<String>, next: Option<Vec<String>>, cx: &mut Context<Self>) {
        let before = self.now(cx);
        self.shared.edit(cx, move |c| {
            c.characters = preview_layout::reorder(&c.characters, &who, next.as_deref());
        });
        self.keep(before, None, cx);
    }

    /// Move what's picked, its corner to `at`, each on its monitor.
    pub fn move_picked(&mut self, at: Spot, cx: &mut Context<Self>) {
        let size = self.size(cx);
        let on = |p: &Place| monitor_rect(&self.monitors, p.at, size);
        let picked = self.picked_places(cx).into_iter();
        let parts: Vec<_> = picked.map(|p| (p.who.clone(), p.at, on(&p))).collect();
        let Some(all) = self.all_monitors().filter(|_| !parts.is_empty()) else {
            return;
        };
        let (group, _) = Group::new(parts, size);
        let at = group.keep(at, all);
        let run = format!("move {}", group.names().join(", "));
        let before = self.now(cx);
        self.write(|spots, accounts| group.put(at, spots, accounts));
        self.keep(before, Some(run), cx);
    }

    fn all_monitors(&self) -> Option<Rect> {
        let all = self.monitors.iter().map(|m| m.rect);
        all.reduce(|a, b| a.with(&b))
    }

    /// Give each of the place picked one of its own, beside it.
    pub fn split(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.picked_place(cx) else {
            return;
        };
        let stays = self.face(&place, cx).clone();
        let size = self.size(cx);
        let mut taken: Vec<Spot> = self.places(cx).0.iter().map(|p| p.at).collect();
        let on = monitor_rect(&self.monitors, place.at, size);
        let mut moves = Vec::new();
        for name in place.who.iter().filter(|n| **n != stays) {
            let at = beside(place.at, size, on, &taken);
            taken.push(at);
            moves.push((name.clone(), at));
        }
        self.picked = vec![stays.clone()];
        self.change(
            move |spots, accounts| {
                preview_layout::pin(&stays, spots, accounts);
                spots.extend(moves);
            },
            cx,
        );
    }

    /// Whether others of the account have a place elsewhere.
    pub fn has_alts_elsewhere(&self, place: &Place, places: &[Place]) -> bool {
        let mut others = places.iter().filter(|p| p.at != place.at);
        place.account.is_some() && others.any(|p| p.account == place.account)
    }

    /// Bring all of the account to the place picked.
    pub fn stack(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.picked_place(cx) else {
            return;
        };
        self.change(
            move |spots, accounts| {
                let mates = accounts.of(&place.who[0]).map(|a| a.characters.clone());
                put(&mates.unwrap_or_default(), place.at, spots, accounts);
            },
            cx,
        );
    }

    /// Place somebody who has none, where there's room.
    pub fn place_free(&mut self, name: &str, cx: &mut Context<Self>) {
        let places = self.places(cx).0;
        let size = self.size(cx);
        let on = self.chosen(cx);
        let on = on.or_else(|| Some(self.drawn(&places, cx).first()?.rect));
        let Some(on) = on else { return };
        let taken: Vec<Spot> = places.iter().map(|p| p.at).collect();
        let at = preview_layout::free_spot(on, size, &taken);
        let name = name.to_string();
        self.picked = vec![name.clone()];
        self.change(
            move |spots, _| {
                spots.insert(name, at);
            },
            cx,
        );
    }

    // ---- dragging ---------------------------------------------------------

    /// Take hold of these, each with where it is if it has a place, at `from`
    /// on the desktop, or else in the middle.
    pub fn hold(
        &mut self,
        who: Vec<(Vec<String>, Option<Spot>)>,
        from: Option<Spot>,
        area: Rect,
        cx: &mut Context<Self>,
    ) {
        // The Wayland previews stay on the monitor of their client, or on the
        // one chosen: the manager would put them back.
        let is_bound = crate::preview_wayland::should_use();
        let (size, chosen) = (self.size(cx), self.chosen(cx));
        let parts = who.into_iter().map(|(who, at)| {
            let own = at.filter(|_| is_bound);
            let own = own.and_then(|at| monitor_rect(&self.monitors, at, size));
            (who, at.unwrap_or_default(), chosen.or(own))
        });
        let parts: Vec<_> = parts.collect();
        let first = parts.first().and_then(|p| p.2);
        let bound = first.filter(|on| parts.iter().all(|p| p.2 == Some(*on)));
        let (group, at) = Group::new(parts, size);
        let grip = match from {
            Some(from) => (from.0 - at.0, from.1 - at.1),
            None => (size.0 / 2, size.1 / 2),
        };
        self.held = Some(Held {
            group,
            at,
            grip,
            bound,
            on: bound,
            before: self.now(cx),
            guides: Guides::default(),
            onto: None,
            area,
        });
        cx.notify();
    }

    /// The pointer went to `to`. Edges nearer than `near` snap.
    pub fn drag(&mut self, to: Spot, near: Option<i32>, cx: &mut Context<Self>) {
        let size = self.size(cx);
        let Some(held) = &self.held else { return };
        let on = held.bound.or_else(|| {
            let under = self.monitors.iter().find(|m| m.rect.contains(to.0, to.1));
            Some(under.or(self.monitors.first())?.rect)
        });
        let (Some(on), Some(all)) = (on, self.all_monitors()) else {
            return;
        };
        let group = &held.group;
        // Without those held, as they'd stack with whom they come near.
        let mut people = self.people(cx);
        people.retain(|n| !group.has(n));
        let others = self.places_of(&people, cx).0;
        let account = group.first().first().and_then(|n| self.accounts.of(n));
        let is_mate = |p: &&Place| account.is_some_and(|a| p.account == Some(a.id));
        let under = |p: &&Place| Rect::new(p.at, size).contains(to.0, to.1);
        // Several stay as they are to each other: they don't stack.
        let mut mates = others.iter().filter(|_| group.is_one()).filter(is_mate);
        let onto = mates.find(under).map(|p| p.at);
        let fits = group.size.0 <= on.w && group.size.1 <= on.h;
        let room = if fits { on } else { all };
        let at = group.keep((to.0 - held.grip.0, to.1 - held.grip.1), room);
        let (at, guides) = match (onto, near) {
            (Some(onto), _) => (onto, Guides::default()),
            (None, Some(near)) => {
                let edges: Vec<Rect> = others.iter().map(|p| Rect::new(p.at, size)).collect();
                preview_layout::snap(Rect::new(at, group.size), &edges, on, near)
            }
            (None, None) => (at, Guides::default()),
        };
        let at = group.keep(at, room);
        self.seen = positions(|p| {
            group.put(at, &mut p.positions, &self.accounts);
            p.positions.clone()
        });
        if let Some(held) = &mut self.held {
            (held.at, held.on, held.guides, held.onto) = (at, Some(on), guides, onto);
        }
        preview_positions::changed();
        cx.notify();
    }

    /// Let go of it, where it is.
    pub fn drop(&mut self, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take() {
            self.picked = held.group.names();
            positions(|p| p.save());
            self.keep(held.before, None, cx);
        }
    }

    /// Let go of it, where it was.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take() {
            self.seen = held.before.spots.clone();
            positions(|p| p.positions = held.before.spots);
            preview_positions::changed();
            cx.notify();
        }
    }
}

fn monitor_rect(monitors: &[Monitor], at: Spot, size: (i32, i32)) -> Option<Rect> {
    preview_layout::monitor_of(monitors, at, size).map(|m| m.rect)
}

/// The next free spot right of `at`, then left of it, then under and over it,
/// or anywhere.
fn beside(at: Spot, (w, h): (i32, i32), on: Option<Rect>, taken: &[Spot]) -> Spot {
    let Some(on) = on else { return at };
    let is_free = |spot: &Spot| {
        let here = Rect::new(*spot, (w, h));
        on.keep(*spot, (w, h)) == *spot
            && !taken.iter().any(|t| Rect::new(*t, (w, h)).overlaps(&here))
    };
    let ways = [(w, 0), (-w, 0), (0, h), (0, -h)];
    let steps = ways
        .into_iter()
        .flat_map(|(x, y)| (1..=16).map(move |n| (at.0 + n * x, at.1 + n * y)));
    let mut steps = steps.filter(is_free);
    steps
        .next()
        .unwrap_or_else(|| preview_layout::free_spot(on, (w, h), taken))
}

/// Put the characters in the order they had in `order`.
fn arrange(c: &mut Config, order: &[String]) {
    let place = |n: &String| order.iter().position(|o| o == n).unwrap_or(usize::MAX);
    c.characters.sort_by_key(place);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_goes_right_then_left() {
        let on = Some(Rect::new((0, 0), (1000, 300)));
        let size = (400, 200);
        assert_eq!(beside((0, 0), size, on, &[(0, 0)]), (400, 0));
        assert_eq!(beside((500, 0), size, on, &[(500, 0)]), (100, 0));
    }

    #[test]
    fn an_order_taken_back_keeps_who_was_added() {
        let mut c = Config::build_default(1920, 1080);
        c.characters = ["New", "Cleo", "Ana"].map(String::from).into();
        arrange(&mut c, &["Ana", "Gone", "Cleo"].map(String::from));
        assert_eq!(c.characters, ["Ana", "Cleo", "New"]);
    }
}
