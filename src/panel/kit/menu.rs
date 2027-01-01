//! Context menu (docs/design.md, Context menu): items of 22 px in groups,
//! with a column for icons, checkboxes and radio buttons, and submenus one
//! level deep. It opens at the pointer, at a row for the keyboard, or under
//! a window's `⋮`, and stays inside the window.
//!
//! The view keeps a [`ContextMenu`] entity, draws it as its last child, and
//! calls [`ContextMenu::open`] from a right click and from the row's `⋮`
//! button. A click beside it, Escape, or leaving the window closes it. The
//! arrows move in it, Right opens a submenu, Left leaves it, Enter and Space
//! pick once they come up, as a button's do: held down they'd do it again.
//! A checkbox and a radio button leave it open. Where one of them changes
//! the others, the view opens it with [`ContextMenu::open_live`], which has
//! the items made again after each.
//!
//! A submenu can begin with a row of characters ([`MenuItem::faces`]), which
//! stays above its field and what scrolls. A click on one ticks it and leaves
//! the menu open, Left and Right go along them, and Up and Down from line to
//! line and out of them.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    anchored, deferred, div, img, point, prelude::*, size as area, svg, AnyElement, App, Bounds,
    ClickEvent, Context, Div, FocusHandle, FontWeight, Hsla, IntoElement, KeyDownEvent, KeyUpEvent,
    MouseButton, MouseMoveEvent, Pixels, Point, Render, RenderImage, Role, ScrollHandle,
    SharedString, Size, Subscription, Task, Toggled, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{window_paddings, Icon};

use super::layout::{tip_of_chosen, where_drawn, DrawnAt, Tip as _};
use super::{checkbox, frame, icons, radio, search};
use crate::panel::theme::{self, color, size, text, tokens};
use crate::panel::tokens::Tokens;

type Pick = Rc<dyn Fn(&mut Window, &mut App)>;
pub type Switch = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
    /// What it's of, where others may have the same label.
    id: Option<u64>,
    /// What a screen reader says first: what's chosen with it.
    of: Option<SharedString>,
    icon: Option<Icon>,
    /// Before the label: a character's portrait, or an icon until it's there.
    portrait: Option<Option<Arc<RenderImage>>>,
    /// At the right, and the widest text there may be in its place later.
    right: SharedString,
    widest: &'static str,
    /// Quieter, after the label: cut first where there's no room.
    beside: SharedString,
    /// Small icons right after the label, as SVG: what `more` says of it.
    marks: Vec<&'static [u8]>,
    /// More about it, which only its tooltip and a screen reader say.
    more: SharedString,
    /// It does nothing now, and what's at the right says why: the keys stop
    /// at it, for a screen reader to say so.
    blocked: bool,
    /// Whom it's for, as small portraits at the right.
    people: Option<People>,
    /// Typing in its submenu filters it, in a field at the top.
    filters: bool,
    /// What else finds it there, unsaid.
    finds: SharedString,
    /// It's about the whole list, and stays when that's filtered.
    is_note: bool,
    does: Does,
}

/// One of the characters in a row of them.
#[derive(Clone)]
pub struct Face {
    pub name: SharedString,
    /// The rest of its tooltip.
    pub more: SharedString,
    /// Last in it, and not read out: it would be for each of them.
    pub hint: SharedString,
    pub on: bool,
    /// It can't be ticked now: `more` says why.
    pub blocked: bool,
    pub picture: Option<Arc<RenderImage>>,
    pub switch: Switch,
    /// Ticks no other: for Alt and a click.
    pub only: Option<Pick>,
}

/// A row of characters to tick, after two buttons: for all of them, and for
/// the one that's flown.
#[derive(Clone)]
struct Faces {
    buttons: [Face; Faces::BUTTONS],
    each: Vec<Face>,
}

impl Faces {
    const BUTTONS: usize = 2;

    /// The buttons, then the characters.
    fn all(&self) -> impl Iterator<Item = &Face> {
        self.buttons.iter().chain(&self.each)
    }

    fn at(&self, i: usize) -> Option<&Face> {
        self.all().nth(i)
    }

    fn lines(&self) -> usize {
        self.each.len().div_ceil(size::MENU_FACES)
    }

    /// Where an arrow key leads from `i`. None if that's out of the row.
    fn step(&self, i: usize, key: &str) -> Option<usize> {
        let (first, line) = (Faces::BUTTONS, size::MENU_FACES);
        let last = first + self.each.len() - 1;
        // The buttons are on the first line.
        let from = i.max(first);
        match key {
            "left" => i.checked_sub(1),
            "right" => Some((i + 1).min(last)),
            "up" => i.checked_sub(line).filter(|i| *i >= first),
            // The last line may be shorter.
            "down" if (from - first) / line + 1 < self.lines() => Some((from + line).min(last)),
            _ => None,
        }
    }
}

/// Some characters' portraits, of those `there` may be.
#[derive(Clone)]
struct People {
    /// Only for a screen reader: a tooltip would be over the items above.
    names: SharedString,
    pictures: Vec<Option<Arc<RenderImage>>>,
    there: usize,
}

impl People {
    /// How many aren't drawn, of `all`.
    fn more(all: usize) -> Option<String> {
        let more = all.saturating_sub(size::MENU_PEOPLE);
        (more > 0).then(|| format!("+{more}"))
    }
}

/// How long the pointer is on an item until its submenu opens, or another's
/// closes: passing by opens none.
const OPENS: Duration = Duration::from_millis(120);
/// The same of one that it crosses on its way to the submenu that's open,
/// since it last moved.
const RESTS: Duration = Duration::from_millis(300);

#[derive(Clone)]
enum Does {
    /// Nothing now: it's shown as disabled.
    Nothing,
    /// Nothing ever: it says what those after it are.
    Heading,
    Pick(Pick),
    /// Whether it's checked, and what to call with the new value.
    Check(bool, Switch),
    /// Whether it's the one chosen of those in its group.
    Choose(bool, Pick),
    Open(Groups),
    /// Characters to tick, each on its own.
    Faces(Box<Faces>),
}

impl MenuItem {
    /// `label` in Title Case.
    pub fn new(
        label: impl Into<SharedString>,
        pick: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::made(label.into(), Does::Pick(Rc::new(pick)))
    }

    /// A checkbox, which leaves the menu open. `switch` gets the new value.
    pub fn check(
        label: impl Into<SharedString>,
        on: bool,
        switch: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::made(label.into(), Does::Check(on, Rc::new(switch)))
    }

    /// A radio button, one of those in its group, which leaves the menu
    /// open. `of` is what they choose, for screen readers.
    pub fn radio(
        of: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on: bool,
        pick: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        MenuItem {
            of: Some(of.into()),
            ..Self::made(label.into(), Does::Choose(on, Rc::new(pick)))
        }
    }

    /// What makes a window's rows smaller, or as they were. `switch` gets
    /// the new value.
    pub fn compact_mode(on: bool, switch: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        let (label, icon) = match on {
            true => ("Disable Compact Mode", icons::NOT_COMPACT),
            false => ("Enable Compact Mode", icons::COMPACT),
        };
        MenuItem::new(label, move |window, cx| switch(!on, window, cx)).icon(icon)
    }

    /// One that opens others beside it, once the pointer rests on it, and does
    /// nothing else: a press only opens it at once.
    pub fn submenu(label: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        Self::submenu_of(label, vec![items])
    }

    /// The same, in groups.
    pub fn submenu_of(label: impl Into<SharedString>, groups: Groups) -> Self {
        Self::made(label.into(), Does::Open(without_empty(groups)))
    }

    /// What the items after it are, in their group.
    pub fn heading(label: impl Into<SharedString>) -> Self {
        Self::made(label.into(), Does::Heading)
    }

    /// What the list doesn't have, say, at its end.
    pub fn note(label: impl Into<SharedString>) -> Self {
        let mut note = Self::heading(label);
        note.is_note = true;
        note
    }

    /// Words that find it in a filtered submenu, though it doesn't say them.
    pub fn finds(mut self, words: impl Into<SharedString>) -> Self {
        self.finds = words.into();
        self
    }

    /// Its submenu has a field at the top: what's typed filters it, by all
    /// that its items say, and by [`Self::finds`].
    pub fn filtered(mut self, filters: bool) -> Self {
        self.filters = filters;
        self
    }

    /// Whether it says all that's typed.
    fn has(&self, typed: &str) -> bool {
        search::finds(&[&self.label, &self.right, &self.more, &self.finds], typed)
    }

    /// A row of characters, the first of a submenu: `all` ticks them all,
    /// `flown` the one that's flown, and each of `each` itself.
    pub fn faces(label: impl Into<SharedString>, all: Face, flown: Face, each: Vec<Face>) -> Self {
        let buttons = [all, flown];
        Self::made(label.into(), Does::Faces(Box::new(Faces { buttons, each })))
    }

    fn made(label: SharedString, does: Does) -> Self {
        MenuItem {
            label,
            id: None,
            of: None,
            icon: None,
            portrait: None,
            right: SharedString::default(),
            widest: "",
            beside: SharedString::default(),
            marks: Vec::new(),
            more: SharedString::default(),
            blocked: false,
            people: None,
            filters: false,
            finds: SharedString::default(),
            is_note: false,
            does,
        }
    }

    /// Tells it from others with the same label.
    pub fn id(mut self, id: u64) -> Self {
        self.id = Some(id);
        self
    }

    /// Words at its right: what's chosen in its submenu, or more about it.
    pub fn right(mut self, says: impl Into<SharedString>) -> Self {
        self.right = says.into();
        self
    }

    /// Quieter words after its label, for what [`Self::more`] says too: they
    /// give way to the label and to what's at the right.
    pub fn beside(mut self, says: impl Into<SharedString>) -> Self {
        self.beside = says.into();
        self
    }

    /// Icons after its label, for what [`Self::more`] says.
    pub fn marks(mut self, marks: Vec<&'static [u8]>) -> Self {
        self.marks = marks;
        self
    }

    /// More about it, in its tooltip and for screen readers.
    pub fn more(mut self, says: impl Into<SharedString>) -> Self {
        self.more = says.into();
        self
    }

    /// Room at its right for this, or for what's there now if that's wider:
    /// nothing moves when the one takes the other's place.
    pub fn room_for(mut self, widest: &'static str) -> Self {
        self.widest = widest;
        self
    }

    /// It can't be picked now, and `why`, if it can't.
    pub fn blocked(mut self, why: Option<impl Into<SharedString>>) -> Self {
        if let Some(why) = why {
            self.right = why.into();
            self.blocked = true;
        }
        self
    }

    /// A character's portrait before its label, once it's there.
    pub fn portrait(mut self, picture: Option<Arc<RenderImage>>) -> Self {
        self.portrait = Some(picture);
        self
    }

    /// Small portraits of those it's for at its right, five and how many more,
    /// with room for as many as `there` are: nothing moves as they change.
    pub fn people(
        mut self,
        names: impl Into<SharedString>,
        pictures: Vec<Option<Arc<RenderImage>>>,
        there: usize,
    ) -> Self {
        self.people = Some(People {
            names: names.into(),
            pictures,
            there,
        });
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        if disabled {
            self.does = Does::Nothing;
        }
        self
    }

    /// The groups it opens.
    fn groups(&self) -> &[Vec<MenuItem>] {
        match &self.does {
            Does::Open(groups) if !self.blocked => groups,
            _ => &[],
        }
    }

    fn inside(&self) -> Vec<&MenuItem> {
        self.groups().iter().flatten().collect()
    }

    /// Whether the keys pass it by.
    fn is_passed(&self) -> bool {
        matches!(self.does, Does::Nothing | Does::Heading) && !self.blocked
    }

    /// Its tooltip, if it needs one: all it says where that's `cut`, or
    /// what's at its right with more about it.
    fn tip(&self, cut: bool) -> Option<String> {
        if !cut && self.more.is_empty() {
            return None;
        }
        let about = [&self.right, &self.more].map(|s| s.as_ref());
        let about = about.into_iter().filter(|s: &&str| !s.is_empty());
        let about = about.collect::<Vec<_>>().join(" · ");
        let says = [self.label.as_ref()].into_iter().filter(|_| cut);
        let says = says.chain([about.as_str()]).filter(|s| !s.is_empty());
        Some(says.collect::<Vec<_>>().join("\n"))
    }

    /// Whether it's the same one, whatever it says now.
    fn is(&self, other: &MenuItem) -> bool {
        (self.id, &self.of, &self.label) == (other.id, &other.of, &other.label)
    }

    /// This, as it is in `new` now, with the rows it had: those that went
    /// stay, and those that came wait.
    fn with_news(&self, new: &MenuItem) -> MenuItem {
        let does = match (&self.does, &new.does) {
            (Does::Open(rows), Does::Open(now)) => Does::Open(with_news(rows, now)),
            (Does::Faces(was), Does::Faces(now)) => {
                let face = |was: &Face| now.each.iter().find(|f| f.name == was.name);
                let each = was.each.iter().map(|f| face(f).unwrap_or(f).clone());
                Does::Faces(Box::new(Faces {
                    buttons: now.buttons.clone(),
                    each: each.collect(),
                }))
            }
            (Does::Open(_), _) => return self.clone(),
            _ => new.does.clone(),
        };
        MenuItem {
            does,
            // Its field would move the rows.
            filters: self.filters,
            ..new.clone()
        }
    }

    fn row(&self) -> Option<&Faces> {
        match &self.does {
            Does::Faces(faces) => Some(faces),
            _ => None,
        }
    }

    fn height(&self) -> Pixels {
        match &self.does {
            Does::Check(..) | Does::Choose(..) => size::MENU_CHECK,
            Does::Faces(faces) => size::MENU_FACE_STEP * faces.lines() as f32,
            _ => size::MENU_ITEM,
        }
    }
}

/// A menu's groups, with a line between them.
pub type Groups = Vec<Vec<MenuItem>>;

/// Makes the groups as they are now.
type Make = Rc<dyn Fn(&App) -> Groups>;

struct Open {
    groups: Groups,
    /// If they change while it's open.
    make: Option<Make>,
    at: Point<Pixels>,
    /// How much higher it ends when it goes up from there: not over the row
    /// it's for.
    row: Pixels,
    /// With no room at its right it moves left, not to the other side.
    slides: bool,
    /// The item pointed at, or chosen with the keys, counted over all groups.
    lit: Option<usize>,
    /// The submenu that's open, by its item, and what's lit in it.
    sub: Option<(usize, Option<usize>)>,
    /// Which one, of the row of characters that's lit in the submenu.
    face: Option<usize>,
    /// The keys lit it, not the pointer.
    by_key: bool,
    /// Enter or Space went down in it, and hasn't come up.
    held: bool,
    /// Alt was down with it.
    alt: bool,
    /// Where the pointer was a few pixels ago: which way it goes.
    came_from: Point<Pixels>,
    /// Where the pointer was last.
    seen: Point<Pixels>,
    /// What had the keyboard.
    before: Option<FocusHandle>,
    /// What was typed to filter the submenu that's open.
    typed: String,
    /// What's lit there is the first that was found: neither the pointer nor
    /// the keys went to it.
    is_first: bool,
    /// There are other rows for the submenu, which wait for the pointer and
    /// the keys to leave it: nothing is to move under them.
    late: bool,
}

impl Open {
    fn items(&self) -> Vec<&MenuItem> {
        self.groups.iter().flatten().collect()
    }

    /// It has `new` now. While something is lit in the submenu no row comes or
    /// goes, but each says what's true: a click there goes by it.
    fn take(&mut self, new: Groups) {
        let is_in_it = self.is_in_sub();
        let found = self.found();
        let same_rows = |of: usize| {
            labels(&self.groups) == labels(&new) && rows_in(&self.groups, of) == rows_in(&new, of)
        };
        self.late = is_in_it && self.sub.is_some_and(|(of, _)| !same_rows(of));
        let new = match self.late {
            true => with_news(&self.groups, &new),
            false => new,
        };
        let was = std::mem::replace(&mut self.groups, new);
        let was: Vec<&MenuItem> = was.iter().flatten().collect();
        let now = self.items();
        let stays = |i: usize| match (was.get(i), now.get(i)) {
            (Some(was), Some(now)) => was.is(now),
            _ => false,
        };
        let lit = self.lit.filter(|i| stays(*i));
        // Or there's nothing to choose there any more.
        let is_over = |of: usize| !stays(of) || now[of].inside().is_empty();
        let is_over = self.sub.is_some_and(|(of, _)| is_over(of));
        self.lit = lit;
        if is_over {
            self.put_sub(None);
        }
        if let Some((of, lit)) = self.sub {
            if !self.items()[of].filters {
                self.typed.clear();
            } else if lit.is_none() || self.is_first {
                self.light_found(of);
                // More came, maybe over it: Enter still picks the same.
                let listed = self.listed(of);
                let same = |was: MenuItem| listed.iter().flatten().position(|i| was.is(i));
                if let Some(at) = found.and_then(same) {
                    self.sub = Some((of, Some(at)));
                }
            }
        }
    }

    fn is_in_sub(&self) -> bool {
        !self.is_first && self.sub.is_some_and(|(_, lit)| lit.is_some())
    }

    /// The first that was found, if that's what is lit.
    fn found(&self) -> Option<MenuItem> {
        let (of, lit) = self.sub.filter(|_| self.is_first)?;
        self.listed(of).into_iter().flatten().nth(lit?)
    }

    /// What the submenu of this item lists, of what's typed.
    fn listed(&self, of: usize) -> Groups {
        let groups = self.items().get(of).map(|item| item.groups().to_vec());
        let groups = groups.unwrap_or_default();
        if !search::asks(&self.typed) {
            return groups;
        }
        let (faces, others): (Vec<_>, Vec<_>) =
            (groups.into_iter().flatten()).partition(|i| i.row().is_some());
        let (notes, items): (Vec<_>, Vec<_>) = (others.into_iter())
            .filter(|i| i.is_note || !matches!(i.does, Does::Heading))
            .partition(|i| i.is_note);
        let mut found: Vec<MenuItem> = items.into_iter().filter(|i| i.has(&self.typed)).collect();
        if found.is_empty() {
            found.push(MenuItem::heading("Nothing matches."));
        }
        without_empty(vec![faces, found, notes])
    }

    /// Another submenu, or none, has nothing typed.
    fn put_sub(&mut self, sub: Option<(usize, Option<usize>)>) {
        if sub.map(|(of, _)| of) != self.sub.map(|(of, _)| of) {
            self.typed.clear();
        }
        (self.face, self.is_first) = (None, false);
        self.sub = sub;
    }

    /// The keys go into the submenu of `of`: to its first place, so that Enter
    /// is all it takes, or to the characters if there's none to go to.
    fn enter(&mut self, of: usize) {
        self.put_sub(Some((of, None)));
        self.light(first(&self.listed(of).iter().flatten().collect::<Vec<_>>()));
    }

    /// The keys are on `item` of the submenu that's open.
    fn light(&mut self, item: Option<usize>) {
        let Some((of, _)) = self.sub else { return };
        let listed = self.listed(of);
        let is_row = |i: usize| listed.iter().flatten().nth(i)?.row();
        self.face = item.and_then(is_row).map(|_| Faces::BUTTONS);
        (self.by_key, self.is_first) = (true, false);
        self.sub = Some((of, item));
    }

    /// The row of characters, if one of them is lit.
    fn on_face(&self) -> Option<(Faces, usize)> {
        let (of, lit) = self.sub?;
        let listed = self.listed(of);
        let row = listed.iter().flatten().nth(lit?)?.row()?;
        Some((row.clone(), self.face?))
    }

    /// Whether a key is for the field of the submenu that's open, and what
    /// it says then. The first one found is lit, for Enter to pick.
    fn types(&mut self, ev: &KeyDownEvent) -> bool {
        let Some((of, _)) = self.sub else {
            return false;
        };
        if !self.items().get(of).is_some_and(|item| item.filters) {
            return false;
        }
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        match (ev.keystroke.key.as_str(), &ev.keystroke.key_char) {
            ("backspace", _) if !self.typed.is_empty() => {
                self.typed.pop();
            }
            // Space picks until something is typed.
            ("space", _) if self.typed.is_empty() || self.face.is_some() => return false,
            (_, Some(says)) if !says.is_empty() && !says.contains(char::is_control) => {
                self.typed.push_str(says);
            }
            _ => return false,
        }
        self.light_found(of);
        true
    }

    fn light_found(&mut self, of: usize) {
        let listed = self.listed(of);
        let mut items = listed.iter().flatten();
        let first = items.position(|i| !i.is_passed() && i.row().is_none());
        let first = first.filter(|_| search::asks(&self.typed));
        self.sub = Some((of, first));
        (self.face, self.is_first) = (None, first.is_some());
    }

    /// Check an item, uncheck it, or choose it over the others of its group:
    /// what to call then, if that changes something.
    fn switch(&mut self, item: usize, in_sub: bool) -> Option<Pick> {
        let mut at = item;
        let groups = match self.sub.filter(|_| in_sub) {
            Some((of, _)) => match &mut self.groups.iter_mut().flatten().nth(of)?.does {
                Does::Open(groups) => groups,
                _ => return None,
            },
            None => &mut self.groups,
        };
        let group = groups.iter_mut().find(|group| {
            let here = at < group.len();
            if !here {
                at -= group.len();
            }
            here
        })?;
        match &mut group.get_mut(at)?.does {
            Does::Check(on, switch) => {
                *on = !*on;
                let (on, switch) = (*on, switch.clone());
                Some(Rc::new(move |window, cx| switch(on, window, cx)))
            }
            Does::Choose(false, pick) => {
                let pick = pick.clone();
                for (i, item) in group.iter_mut().enumerate() {
                    if let Does::Choose(on, _) = &mut item.does {
                        *on = i == at;
                    }
                }
                Some(pick)
            }
            _ => None,
        }
    }

    /// Where the menu is, and the submenu that's open.
    fn places(&self, window: &Window, cx: &App) -> (Bounds<Pixels>, Option<Bounds<Pixels>>) {
        // Not over the shadow around the window.
        let around = window_paddings(window);
        let corner = point(around.left, around.top);
        let room = content_size(window);
        let menu = measure_groups(&self.groups, window, cx);
        let mut at = self.at - corner;
        if self.slides {
            at.x = at.x.min(room.width - menu.width);
        }
        let menu = fit(at, self.row, menu, room);
        let sub = self.sub.and_then(|(of, _)| {
            let item = *self.items().get(of)?;
            let at = (top_of(&self.groups, of, menu), item.height());
            let whole = beside(menu, at, measure(item, item.groups(), window, cx), room);
            if self.typed.is_empty() {
                return Some(whole);
            }
            // The field stays where it is, and as wide.
            let left = measure(item, &self.listed(of), window, cx).height;
            let left = area(whole.size.width, left.min(whole.size.height));
            Some(Bounds::new(whole.origin, left))
        });
        let place = |menu: Bounds<Pixels>| Bounds::new(menu.origin + corner, menu.size);
        (place(menu), sub.map(place))
    }
}

pub struct ContextMenu {
    open: Option<Open>,
    focus: FocusHandle,
    /// The item the pointer is on, until it has been there for that long.
    waits: Option<((usize, Duration), Task<()>)>,
    /// Of the submenu, which can be higher than the window.
    scroll: ScrollHandle,
    /// Where the character is that the keys are on, for its tooltip.
    face_at: DrawnAt,
    _active: Subscription,
}

impl ContextMenu {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ContextMenu {
            open: None,
            focus: cx.focus_handle(),
            waits: None,
            scroll: ScrollHandle::new(),
            face_at: DrawnAt::default(),
            _active: cx.observe_window_activation(window, |menu, window, cx| {
                if !window.is_window_active() {
                    menu.close(window, cx);
                }
            }),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the pointer or the keys are on something in a submenu: no row
    /// may come or go there.
    pub fn is_in_submenu(&self) -> bool {
        self.open.as_ref().is_some_and(Open::is_in_sub)
    }

    /// Open it at `at` in the window. `by_key`: with its first item lit,
    /// under a row this high.
    pub fn open(
        &mut self,
        groups: Groups,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show(groups, None, at, by_key, false, window, cx);
    }

    /// The same, with what `make` makes now, and again after each change in
    /// it and with [`Self::renew`].
    pub fn open_live(
        &mut self,
        make: impl Fn(&App) -> Groups + 'static,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = make(cx);
        self.show(groups, Some(Rc::new(make)), at, by_key, false, window, cx);
    }

    /// The same, right under a button that's drawn at `button`. With no room at
    /// its right it moves left, as far as it has to.
    pub fn open_under(
        &mut self,
        make: impl Fn(&App) -> Groups + 'static,
        button: Bounds<Pixels>,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = make(cx);
        let (make, at) = (Rc::new(make), button.bottom_left());
        let by_key = by_key.then_some(Pixels::ZERO);
        self.show(groups, Some(make), at, by_key, true, window, cx);
    }

    /// What it says may be something else now.
    pub fn renew(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        if let Some(make) = open.make.clone() {
            open.take(without_empty(make(cx)));
            cx.notify();
        }
    }

    /// Open a window's menu, from its `⋮` with its middle at `middle`.
    /// `by_key`: with its first item lit.
    pub fn open_for_window(
        &mut self,
        groups: Groups,
        middle: Point<Pixels>,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = middle + point(-size::WINDOW_MENU_LEFT, size::WINDOW_MENU_DOWN);
        let by_key = by_key.then_some(Pixels::ZERO);
        self.show(groups, None, at, by_key, true, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        groups: Groups,
        make: Option<Make>,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        slides: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = without_empty(groups);
        if groups.is_empty() {
            return;
        }
        let before = match self.open.take() {
            Some(open) => open.before,
            None => window.focused(cx),
        };
        let mut open = Open {
            groups,
            make,
            at,
            row: by_key.unwrap_or_default(),
            slides,
            lit: None,
            sub: None,
            face: None,
            by_key: false,
            held: false,
            alt: false,
            came_from: at,
            seen: window.mouse_position(),
            before,
            typed: String::new(),
            is_first: false,
            late: false,
        };
        if by_key.is_some() {
            open.lit = step(&open.items(), None, true);
        }
        self.open = Some(open);
        self.focus.focus(window, cx);
        // Opened by a press: what's under the pointer would take the
        // keyboard next, and no key would reach the menu.
        window.prevent_default();
        cx.notify();
    }

    /// What came while the pointer or the keys were in the submenu.
    fn catch_up(&mut self, cx: &mut Context<Self>) {
        let open = self.open.as_ref();
        if open.is_some_and(|o| o.late && !o.is_in_sub()) {
            self.renew(cx);
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.waits = None;
        if let Some(open) = self.open.take() {
            // Unless what was picked took it.
            if self.focus.is_focused(window) {
                if let Some(before) = open.before {
                    before.focus(window, cx);
                }
            }
            cx.notify();
        }
    }

    /// `item` of the menu, or of the submenu that's open, was clicked.
    fn pick(&mut self, item: usize, in_sub: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.waits = None;
        let Some(open) = &mut self.open else { return };
        let does = {
            let of = match open.sub.filter(|_| in_sub) {
                Some((of, _)) => open.listed(of).into_iter().flatten().nth(item),
                None => open.items().get(item).map(|i| (*i).clone()),
            };
            of.filter(|i| !i.blocked).map(|i| i.does.clone())
        };
        match does {
            Some(Does::Pick(pick)) => {
                self.close(window, cx);
                // It may want to change the view this is being called from.
                window.defer(cx, move |window, cx| pick(window, cx));
            }
            Some(Does::Check(..) | Does::Choose(..)) => {
                if let Some(pick) = open.switch(item, in_sub) {
                    self.change(pick, window, cx);
                }
            }
            Some(Does::Open(_)) => {
                self.scroll.set_offset(Point::default());
                open.put_sub(Some((item, None)));
                self.catch_up(cx);
                cx.notify();
            }
            Some(Does::Nothing | Does::Heading | Does::Faces(_)) | None => {}
        }
    }

    /// Do what leaves it open, then say what it says now.
    fn change(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let menu = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            pick(window, cx);
            let _ = menu.update(cx, |menu, cx| menu.renew(cx));
        });
        cx.notify();
    }

    /// The one that's lit of a row of characters was clicked, with Alt or not.
    fn pick_face(&mut self, alt: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, i)) = self.open.as_ref().and_then(|open| open.on_face()) else {
            return;
        };
        if let Some(face) = row.at(i).filter(|face| !face.blocked) {
            let (on, switch) = (!face.on, face.switch.clone());
            let pick = move |window: &mut Window, cx: &mut App| switch(on, window, cx);
            let only = face.only.clone().filter(|_| alt);
            self.change(only.unwrap_or(Rc::new(pick)), window, cx);
        }
    }

    /// The pointer moved to `at`, over one of a row of characters.
    fn point_face(
        &mut self,
        (item, face): (usize, usize),
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let was = match &self.open {
            Some(open) if open.seen != at => open.face,
            _ => return,
        };
        self.point(item, true, at, window, cx);
        if let Some(open) = &mut self.open {
            open.face = Some(face);
            if was != open.face {
                cx.notify();
            }
        }
    }

    /// The pointer moved to `at`, over an item.
    fn point(
        &mut self,
        item: usize,
        in_sub: bool,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &mut self.open else { return };
        // Told again of the same place, as the menu is drawn anew: it would
        // undo what a key did.
        if std::mem::replace(&mut open.seen, at) == at {
            return;
        }
        let was = (open.lit, open.sub, open.by_key);
        (open.face, open.by_key) = (None, false);
        let from = open.came_from;
        let far = (at - from).magnitude() >= f64::from(size::S4);
        if far {
            open.came_from = at;
        }
        let wait = if in_sub {
            if let Some((of, _)) = open.sub {
                (open.lit, open.sub) = (Some(of), Some((of, Some(item))));
                open.is_first = false;
            }
            None
        } else {
            let sub = open.sub.map(|(of, _)| of);
            let on_its_way = sub.is_some_and(|of| of != item) && {
                let (_, sub) = open.places(window, cx);
                !far || sub.is_some_and(|sub| leads_to(from, at, sub))
            };
            if !on_its_way {
                open.lit = Some(item);
            }
            if sub == Some(item) {
                open.light_found(item);
            }
            let items = open.items();
            let opens = items.get(item).is_some_and(|i| !i.inside().is_empty());
            wait(sub, item, opens, on_its_way)
        };
        if was != (open.lit, open.sub, open.by_key) {
            cx.notify();
        }
        self.catch_up(cx);
        // Too little of a move to tell where it goes changes nothing.
        let waits = self.waits.as_ref().map(|w| w.0);
        match wait {
            None => self.waits = None,
            Some(_) if !far && waits.is_some_and(|w| w.0 == item) => {}
            // Moving on the same item doesn't put it off.
            Some(OPENS) if waits == Some((item, OPENS)) => {}
            Some(wait) => {
                let then = cx.spawn(async move |menu, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = menu.update(cx, |menu, cx| menu.rest_on(item, cx));
                });
                self.waits = Some(((item, wait), then));
            }
        }
    }

    /// The pointer left an item of the menu, for the next one, the submenu or
    /// neither: nothing opens or closes for having been on it.
    fn leave(&mut self, item: usize) {
        if self.waits.as_ref().is_some_and(|w| w.0 .0 == item) {
            self.waits = None;
        }
    }

    /// The pointer stayed on an item: its submenu opens, and another's
    /// closes.
    fn rest_on(&mut self, item: usize, cx: &mut Context<Self>) {
        self.waits = None;
        let Some(open) = &mut self.open else { return };
        let items = open.items();
        let opens = items.get(item).is_some_and(|i| !i.inside().is_empty());
        open.lit = Some(item);
        open.put_sub(opens.then_some((item, None)));
        self.catch_up(cx);
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.waits = None;
        let Some(open) = &mut self.open else { return };
        // Nothing under the menu hears of any key.
        cx.stop_propagation();
        if open.types(ev) {
            open.held = false;
            // The list is another one now, so what waited can join.
            self.scroll.set_offset(Point::default());
            self.catch_up(cx);
            return cx.notify();
        }
        let alt = is_alt_enter(ev) && open.on_face().is_some();
        let presses = frame::is_press(ev) || alt;
        if !presses || !ev.is_held {
            (open.held, open.alt) = (presses, alt);
        }
        let listed = open.sub.map(|(of, _)| open.listed(of)).unwrap_or_default();
        let inside: Vec<&MenuItem> = listed.iter().flatten().collect();
        let filters = (open.sub).is_some_and(|(of, _)| open.items()[of].filters);
        match ev.keystroke.key.as_str() {
            key @ ("down" | "up") => {
                let down = key == "down";
                // In the submenu once something is lit there.
                match (open.sub, open.on_face()) {
                    (_, Some((row, i))) if row.step(i, key).is_some() => {
                        (open.face, open.by_key) = (row.step(i, key), true);
                    }
                    (Some((_, Some(lit))), _) => {
                        let to = step(&inside, Some(lit), down);
                        open.light(to);
                        show_row(&self.scroll, &listed, to);
                    }
                    // The keys are in its field already.
                    (Some(_), _) if filters => {
                        let to = match down {
                            true => first(&inside),
                            false => step(&inside, None, false),
                        };
                        open.light(to);
                        show_row(&self.scroll, &listed, to);
                    }
                    _ => {
                        open.lit = step(&open.items(), open.lit, down);
                        open.put_sub(None);
                    }
                }
            }
            key @ ("left" | "right") if open.on_face().is_some() => {
                let to = open.on_face().and_then(|(row, i)| row.step(i, key));
                match to {
                    Some(_) => (open.face, open.by_key) = (to, true),
                    // Before the first.
                    None => open.put_sub(None),
                }
            }
            // On what's lit there: nothing opens from it.
            "right" if open.sub.is_some_and(|(_, lit)| lit.is_some()) => {}
            "right" => {
                self.scroll.set_offset(Point::default());
                let items = open.items();
                let opens = open.lit.filter(|i| !items[*i].inside().is_empty());
                if let Some(of) = opens {
                    open.enter(of);
                }
            }
            "left" => open.put_sub(None),
            "escape" if !open.typed.is_empty() => {
                open.typed.clear();
                (open.sub, open.is_first) = (open.sub.map(|(of, _)| (of, None)), false);
            }
            "escape" if open.sub.is_some() => open.put_sub(None),
            "escape" | "tab" => return self.close(window, cx),
            // What's lit shows that it's pressed.
            _ => {}
        }
        self.catch_up(cx);
        cx.notify();
    }

    fn key_up(&mut self, ev: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        cx.stop_propagation();
        // Not an arrow that's let go of later.
        let ours = matches!(ev.keystroke.key.as_str(), "enter" | "space");
        if !ours || !std::mem::take(&mut open.held) {
            return;
        }
        cx.notify();
        match (open.sub, open.lit) {
            (Some((_, Some(_))), _) if open.face.is_some() => {
                let alt = open.alt;
                self.pick_face(alt, window, cx)
            }
            (Some((_, Some(lit))), _) => self.pick(lit, true, window, cx),
            (_, Some(lit)) => match open.items()[lit].inside().is_empty() {
                true => self.pick(lit, false, window, cx),
                false => {
                    self.scroll.set_offset(Point::default());
                    open.enter(lit);
                }
            },
            _ => {}
        }
    }

    /// A box of items, at `bounds`.
    #[allow(clippy::too_many_arguments)]
    fn panel(
        &self,
        groups: &[Vec<MenuItem>],
        bounds: Bounds<Pixels>,
        in_sub: bool,
        lit: [Option<usize>; 2],
        field: Option<&str>,
        t: &Tokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = bounds.size.width - size::MENU_ICONS * 2.;
        let mut children: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        let mut head = None;
        for (i, group) in groups.iter().enumerate() {
            // Under the characters it stays with them.
            if i > 0 && !(i == 1 && head.is_some()) {
                children.push(line(t).into_any_element());
            }
            for item in group {
                if let Some(row) = item.row() {
                    let lit = lit.contains(&Some(index));
                    let row = self.faces(&item.label, row, index, lit, t, window, cx);
                    let under = (groups.len() > 1).then(|| line(t));
                    head = Some(
                        div()
                            .flex_none()
                            .pt(size::MENU_PAD)
                            .child(row)
                            .children(under),
                    );
                    index += 1;
                    continue;
                }
                let cut = width(item, Pixels::MAX, window, cx) > room;
                let lit = lit.contains(&Some(index));
                children.push(self.item(item, index, in_sub, lit, cut, t, cx));
                index += 1;
            }
        }
        let inside = div()
            .id(if in_sub { "submenu" } else { "menu" })
            .role(Role::Menu)
            .size_full()
            .overflow_y_scroll()
            .when(in_sub, |d| d.track_scroll(&self.scroll))
            .py(size::MENU_PAD)
            .when(field.is_some() || head.is_some(), |d| d.pt_0())
            .children(children);
        let field = field.map(|typed| {
            let says = match typed.is_empty() {
                true => div().text_color(color(t.text_secondary)).child("Search"),
                false => (div().flex().min_w_0().items_center())
                    .child(div().min_w_0().truncate().child(typed.to_string()))
                    .child(
                        div()
                            .flex_none()
                            .w(size::LINE)
                            .h(size::ICON)
                            .bg(color(t.text)),
                    ),
            };
            let border = match typed.is_empty() {
                true => t.border_field,
                false => t.border_primary,
            };
            let icon = Icon::new(gpui_component::IconName::Search)
                .size(size::ICON)
                .flex_none();
            div()
                .id("filter")
                .role(Role::SearchInput)
                .aria_label(format!("Search: {typed}"))
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .h(size::MENU_FIELD)
                .when(head.is_none(), |d| d.mt(size::MENU_PAD))
                .mb(size::MENU_LINE)
                .mx(size::S8)
                .px(size::S8)
                .bg(color(t.surface_sunken))
                .border_1()
                .border_color(color(border))
                .child(icon.text_color(color(t.text_secondary)))
                .child(says)
        });
        let inside = (div().flex().flex_col().size_full())
            .children(head)
            .children(field)
            .child(div().flex_1().min_h_0().child(inside));
        div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .occlude()
            .bg(color(t.surface_menu))
            .border_1()
            .border_color(color(t.border_popup))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            // A press between two items isn't one beside the menu.
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .child(inside)
            .when(in_sub, |d| d.vertical_scrollbar(&self.scroll))
            .into_any_element()
    }

    /// A row of characters to tick, after its buttons.
    #[allow(clippy::too_many_arguments)]
    fn faces(
        &self,
        label: &SharedString,
        row: &Faces,
        index: usize,
        lit: bool,
        t: &Tokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.open.as_ref();
        let chosen = open.and_then(|open| open.face).filter(|_| lit);
        let by_key = open.is_some_and(|open| open.by_key);
        let held = open.is_some_and(|open| open.held);
        let mut each: Vec<AnyElement> = Vec::new();
        for (i, face) in row.all().enumerate() {
            let on_it = chosen == Some(i);
            let look = match i {
                0 | 1 => {
                    let ink = match (face.blocked, face.on) {
                        (true, _) => t.text_disabled_label,
                        (_, true) => t.primary,
                        _ => t.on_menu().text_secondary,
                    };
                    let icon = [icons::CHARACTERS, icons::PILOT][i];
                    let icon = Icon::new(icon).size(size::ICON);
                    icon.text_color(color(ink)).into_any_element()
                }
                _ => portrait(face, t),
            };
            let says = [&face.name, &face.more, &face.hint];
            let says = says.map(|s| s.as_str());
            let line = |says: &[&str], by| {
                let says = says.iter().copied().filter(|s| !s.is_empty());
                says.collect::<Vec<_>>().join(by)
            };
            let said = line(&says[..2], ", ");
            let says: SharedString = line(&says, "\n").into();
            let tip = (on_it && by_key).then(|| {
                let tip = tip_of_chosen(&says.clone().into(), self.face_at.clone(), window, cx);
                div()
                    .absolute()
                    .inset_0()
                    .child(where_drawn(self.face_at.clone()))
                    .child(tip)
            });
            let face = div()
                .id(("face", i))
                // A second click on the one for who's flown takes nothing away.
                .role(match i {
                    1 => Role::MenuItemRadio,
                    _ => Role::MenuItemCheckBox,
                })
                .aria_toggled(if face.on && !face.blocked {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .aria_label(said)
                .when(on_it, |d| d.aria_active_descendant())
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(size::MENU_FACE_STEP)
                .rounded_full()
                .when(on_it, |d| {
                    let pressed = held && by_key && !face.blocked;
                    d.bg(color(if pressed { t.pressed } else { t.hover }))
                })
                .on_mouse_move(cx.listener(move |menu, ev: &MouseMoveEvent, window, cx| {
                    menu.point_face((index, i), ev.position, window, cx);
                }))
                .tip(says)
                .when(!face.blocked, |d| {
                    d.cursor_pointer()
                        .active(|s| s.bg(color(t.pressed)))
                        .on_click(cx.listener(move |menu, ev: &ClickEvent, window, cx| {
                            // Also for a screen reader, which points at none.
                            if let Some(open) = &mut menu.open {
                                open.sub = open.sub.map(|(of, _)| (of, Some(index)));
                                (open.face, open.is_first) = (Some(i), false);
                            }
                            // Let go of or pressed in the middle of the click,
                            // it's meant all the same.
                            let down = match ev {
                                ClickEvent::Mouse(ev) => ev.down.modifiers.alt,
                                _ => false,
                            };
                            menu.pick_face(down || ev.modifiers().alt, window, cx);
                        }))
                })
                .child(look)
                .children(tip);
            each.push(face.into_any_element());
        }
        let others = each.split_off(Faces::BUTTONS);
        let flown = each.pop();
        div()
            .id("faces")
            .role(Role::Group)
            .aria_label(label.clone())
            .flex()
            .on_mouse_move(cx.listener(move |menu, ev: &MouseMoveEvent, window, cx| {
                menu.point(index, true, ev.position, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(size::MENU_ICONS)
                    .children(each),
            )
            .children(flown)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .w(size::MENU_FACE_STEP * size::MENU_FACES as f32)
                    .children(others),
            )
            .into_any_element()
    }

    /// `cut`: there's no room for all it says.
    #[allow(clippy::too_many_arguments)]
    fn item(
        &self,
        item: &MenuItem,
        index: usize,
        in_sub: bool,
        lit: bool,
        cut: bool,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // One the keys stop at shows it, also if it can't be used.
        let on_it = lit && !item.is_passed();
        if let Does::Heading = item.does {
            return div()
                .id((if in_sub { "sub-heading" } else { "heading" }, index))
                .role(Role::Label)
                .aria_label(item.label.clone())
                .flex()
                .flex_none()
                .items_center()
                .h(size::MENU_ITEM)
                .pl(size::MENU_ICONS)
                .pr(size::S8)
                .text_color(color(t.on_menu().text_secondary))
                .child(div().min_w_0().truncate().child(item.label.clone()))
                .into_any_element();
        }
        let disabled = item.blocked || matches!(item.does, Does::Nothing);
        let opens = !item.inside().is_empty();
        // By the keyboard, which is in the submenu once something is lit there.
        let held = self.open.as_ref().is_some_and(|open| {
            let sub_lit = open.sub.is_some_and(|(_, lit)| lit.is_some());
            open.held && lit && sub_lit == in_sub
        });
        // What a screen reader says is where the keys or the pointer are.
        let reads = on_it
            && self
                .open
                .as_ref()
                .is_some_and(|open| in_sub || open.sub.is_none_or(|(_, lit)| lit.is_none()));
        let (role, checked) = match item.does {
            Does::Check(on, _) => (Role::MenuItemCheckBox, Some(on)),
            Does::Choose(on, _) => (Role::MenuItemRadio, Some(on)),
            _ => (Role::MenuItem, None),
        };
        let icon = match item.does {
            Does::Check(on, _) => Some(checkbox::mark(on, item.blocked, t).into_any_element()),
            Does::Choose(on, _) => Some(radio::mark(on, false, t).into_any_element()),
            _ => (item.icon.clone()).map(|i| i.size(size::ICON).into_any_element()),
        };
        // What was typed is underlined in what it found.
        let typed = self.open.as_ref().map(|open| open.typed.as_str());
        let typed = typed.filter(|typed| in_sub && !disabled && !typed.trim().is_empty());
        let says = |text: &SharedString| match typed {
            Some(typed) => search::marked(text, typed, t).into_any_element(),
            None => text.clone().into_any_element(),
        };
        let said = match &item.of {
            Some(of) => format!("{of}: {}", item.label).into(),
            None => item.label.clone(),
        };
        let said: SharedString = match item.right.is_empty() {
            true => said,
            false => format!("{said}, {}", item.right).into(),
        };
        let people = item.people.as_ref().filter(|_| !item.blocked);
        let more = people.map_or(&item.more, |people| &people.names);
        let said: SharedString = match more.is_empty() {
            true => said,
            false => format!("{said}, {more}").into(),
        };
        let portrait = item.portrait.clone().map(|there| {
            let side = size::MENU_PORTRAIT;
            let icon = || Icon::new(icons::PILOT).size(size::ICON).into_any_element();
            let picture = |p| img(p).size(side).rounded_full().into_any_element();
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(side)
                .mr(size::S8)
                .when(disabled, |d| d.opacity(0.5))
                .child(there.map_or_else(icon, picture))
        });
        let ink = match on_it {
            true => t.text,
            false => t.on_menu().text_secondary,
        };
        let people = people.map(|people| small_portraits(people, color(ink), t));
        let right = match item.right.is_empty() {
            true => None,
            false => {
                let says = div().min_w_0().truncate().child(says(&item.right));
                let mut right = div().flex().min_w(size::MENU_RIGHT_MIN);
                // The name is what it's about: this gives way first. But why
                // it can't be done is always there whole.
                let gives_way = item.beside.is_empty() && !item.blocked;
                right.style().flex_shrink = Some(if gives_way { 1000. } else { 0. });
                Some(right.text_color(color(ink)).child(says))
            }
        };
        let right = right.map(|d| {
            d.items_center()
                .justify_end()
                .ml(size::S16)
                .when(!item.blocked, |d| d.max_w(size::MENU_RIGHT))
        });
        let beside = (!item.beside.is_empty()).then(|| {
            let says = div().min_w_0().truncate().ml(size::S8);
            let mut says = says.child(item.beside.clone());
            says.style().flex_shrink = Some(1000.);
            says.text_color(color(match disabled {
                true => t.text_disabled_label,
                false => ink,
            }))
        });
        // They stay whole: the name gives way.
        let ink = match (disabled, on_it) {
            (true, _) => t.text_disabled_label,
            (_, true) => t.text_strong,
            _ => t.text,
        };
        let marks = item.marks.iter().map(|mark| {
            let mark = svg().data(mark).text_color(color(ink));
            mark.flex_none().size(size::ICON).ml(size::MENU_MARK)
        });
        let marks: Vec<_> = marks.collect();
        let icon = div()
            .flex()
            .flex_none()
            .justify_center()
            .w(size::MENU_ICONS)
            .children(icon);
        div()
            .id((if in_sub { "submenu-item" } else { "menu-item" }, index))
            .role(role)
            .when_some(checked, |d, on| {
                d.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .aria_label(said)
            .when(reads, |d| d.aria_active_descendant())
            .when(opens, |d| {
                let open = self.open.as_ref().and_then(|open| open.sub);
                d.aria_expanded(!in_sub && open.is_some_and(|(of, _)| of == index))
            })
            .flex()
            .flex_none()
            .items_center()
            .h(item.height())
            .pr(size::S8)
            .whitespace_nowrap()
            .when(disabled, |d| d.text_color(color(t.text_disabled_label)))
            .when(on_it, |d| {
                let pressed = held && !disabled;
                d.bg(color(if pressed { t.pressed } else { t.hover }))
            })
            .when(on_it && !disabled, |d| d.text_color(color(t.text_strong)))
            .on_mouse_move(cx.listener(move |menu, ev: &MouseMoveEvent, window, cx| {
                menu.point(index, in_sub, ev.position, window, cx);
            }))
            .when(!in_sub, |d| {
                d.on_hover(cx.listener(move |menu, on: &bool, _, _| {
                    if !on {
                        menu.leave(index);
                    }
                }))
            })
            // Opening takes nothing back: it needn't wait for the release.
            .when(opens, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |menu, _, window, cx| menu.pick(index, in_sub, window, cx)),
                )
            })
            .when_some(item.tip(cut), |d, says| d.tip(says))
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .active(|s| s.bg(color(t.pressed)))
                    .on_click(
                        cx.listener(move |menu, _, window, cx| {
                            menu.pick(index, in_sub, window, cx)
                        }),
                    )
            })
            .child(icon)
            .children(portrait)
            .child(
                div()
                    .flex()
                    .flex_auto()
                    .items_center()
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(says(&item.label)))
                    .children(beside)
                    .children(marks),
            )
            .children(right)
            .children(people)
            .when(opens, |d| {
                d.child(Icon::new(icons::SUBMENU).size(size::ICON).flex_none())
            })
            .into_any_element()
    }
}

/// Whether a key does what Alt and a click do. Alt and Space opens a window's
/// menu on some desktops.
fn is_alt_enter(ev: &KeyDownEvent) -> bool {
    let m = &ev.keystroke.modifiers;
    ev.keystroke.key == "enter" && m.alt && m.number_of_modifiers() == 1
}

/// How long the pointer has to stay on `item` until its submenu, if it
/// `opens` one, takes the place of the one open, `sub` being the item that's
/// of. None if there's nothing to wait for. `on_its_way`: it's going to that
/// one, over the items between.
fn wait(sub: Option<usize>, item: usize, opens: bool, on_its_way: bool) -> Option<Duration> {
    match sub {
        Some(of) if of == item => None,
        Some(_) if on_its_way => Some(RESTS),
        Some(_) => Some(OPENS),
        None => opens.then_some(OPENS),
    }
}

/// A character's portrait in a row of them: with a ring if it's ticked, grey
/// and smaller if not, and with a mark if it can't be.
fn portrait(face: &Face, t: &Tokens) -> AnyElement {
    let on = face.on && !face.blocked;
    let side = match on {
        true => size::MENU_FACE - size::FACE_RING * 2.,
        false => size::MENU_FACE_OFF,
    };
    let picture = match face.picture.clone() {
        Some(there) => {
            let picture = img(there).size(side).rounded_full().grayscale(!on);
            picture.into_any_element()
        }
        None => Icon::new(icons::PILOT).size(size::ICON).into_any_element(),
    };
    let round = div()
        .flex()
        .items_center()
        .justify_center()
        .size(size::MENU_FACE)
        .rounded_full()
        .when(on, |d| {
            d.border(size::MAP_RING).border_color(color(t.primary))
        })
        .child(
            div()
                .when(!on, |d| d.opacity(size::MENU_FACE_DIM))
                .child(picture),
        );
    let mark = face.blocked.then(|| {
        div()
            .absolute()
            .right(size::S2)
            .bottom_0()
            .text_size(text::COUNT)
            .line_height(text::COUNT)
            .font_weight(FontWeight::BOLD)
            .text_color(color(t.act_on))
            .child("!")
    });
    let all = div().relative().child(round).children(mark);
    all.into_any_element()
}

/// Whom an item is for: small portraits, each over the end of the one before.
fn small_portraits(people: &People, ink: Hsla, t: &Tokens) -> Div {
    let side = size::MENU_SMALL_FACE;
    let each = people.pictures.iter().take(size::MENU_PEOPLE);
    let each = each.enumerate().map(|(i, there)| {
        let icon = || {
            Icon::new(icons::PILOT)
                .size(size::ICON_SMALL)
                .into_any_element()
        };
        let picture = |p| img(p).size(side).rounded_full().into_any_element();
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(side)
            .rounded_full()
            .bg(color(t.surface_menu))
            .when(i > 0, |d| d.ml(size::MENU_SMALL_STEP - side))
            .child(there.clone().map_or_else(icon, picture))
    });
    let more = People::more(people.pictures.len());
    let more = more.map(|more| div().ml(size::S4).text_color(ink).child(more));
    div()
        .flex()
        .flex_none()
        .items_center()
        .ml(size::S16)
        .children(each)
        .children(more)
}

/// The line between two groups.
fn line(t: &Tokens) -> Div {
    let line = div().h(size::LINE).bg(color(t.divider));
    div().px(size::MENU_PAD).py(size::MENU_LINE).child(line)
}

/// Where the keys begin in a submenu: after the characters, if something can
/// be picked there.
fn first(items: &[&MenuItem]) -> Option<usize> {
    let places = |i: &&MenuItem| i.row().is_none() && !i.is_passed() && !i.blocked;
    let place = items.iter().position(places);
    place.or_else(|| step(items, None, true))
}

/// Scroll to an item of a submenu. Its characters don't scroll.
fn show_row(scroll: &ScrollHandle, listed: &Groups, item: Option<usize>) {
    let head = listed.iter().flatten().take(1).any(|i| i.row().is_some());
    let row = item.map(|item| row_of(listed, item));
    // Neither does the line under them.
    let row = row.and_then(|row| row.checked_sub(if head { 2 } else { 0 }));
    if let Some(row) = row {
        scroll.scroll_to_item(row);
    }
}

/// The next item from `from` that does something, around the ends.
fn step(items: &[&MenuItem], from: Option<usize>, down: bool) -> Option<usize> {
    let n = items.len();
    let start = match (from, down) {
        (Some(i), _) => i,
        (None, true) => n.checked_sub(1)?,
        (None, false) => 0,
    };
    let by = if down { 1 } else { n.checked_sub(1)? };
    (1..=n)
        .map(|i| (start + i * by) % n)
        .find(|i| !items[*i].is_passed())
}

/// Which of the rows an item is, with the lines between groups.
fn row_of(groups: &[Vec<MenuItem>], item: usize) -> usize {
    let mut before = 0;
    let lines = groups.iter().take_while(|group| {
        before += group.len();
        before <= item
    });
    item + lines.count()
}

/// What the submenu of an item lists, by group: with the same, nothing in it
/// moves.
fn rows_in(groups: &Groups, item: usize) -> Vec<Vec<SharedString>> {
    let item = groups.iter().flatten().nth(item);
    let groups = item.map(|item| item.groups()).unwrap_or_default();
    let label = |item: &MenuItem| match item.row() {
        Some(row) => row
            .each
            .iter()
            .map(|f| f.name.as_ref())
            .collect::<Vec<_>>()
            .join(", ")
            .into(),
        None => item.label.clone(),
    };
    let labels = |group: &Vec<MenuItem>| group.iter().map(label).collect();
    groups.iter().map(labels).collect()
}

fn labels(groups: &Groups) -> Vec<&SharedString> {
    groups.iter().flatten().map(|item| &item.label).collect()
}

/// The rows there `were`, each as it's `now`.
fn with_news(were: &Groups, now: &Groups) -> Groups {
    let one = |was: &MenuItem| {
        let now = now.iter().flatten().find(|item| was.is(item));
        now.map_or_else(|| was.clone(), |now| was.with_news(now))
    };
    let group = |group: &Vec<MenuItem>| group.iter().map(one).collect();
    were.iter().map(group).collect()
}

fn without_empty(groups: Groups) -> Groups {
    groups.into_iter().filter(|g| !g.is_empty()).collect()
}

/// How big the window is, without the shadow around it.
pub fn content_size(window: &Window) -> Size<Pixels> {
    let (all, around) = (window.viewport_size(), window_paddings(window));
    area(
        all.width - around.left - around.right,
        all.height - around.top - around.bottom,
    )
}

/// How wide what an item says is, with `most` at its right.
fn width(item: &MenuItem, most: Pixels, window: &Window, cx: &App) -> Pixels {
    let mut style = window.text_style();
    style.font_family = theme::font(cx);
    let wide = |says: SharedString| {
        let run = style.to_run(says.len());
        let shape = window.text_system();
        shape.shape_line(says, text::DETAIL, &[run], None).width
    };
    if let Some(row) = item.row() {
        let side_by_side = row.each.len().min(size::MENU_FACES) as f32;
        // Up to the menu's edge, but for a little.
        return size::MENU_FACE_STEP * (side_by_side + 1.) + size::S8 - size::MENU_ICONS;
    }
    let mut width = wide(item.label.clone());
    if item.portrait.is_some() {
        width += size::MENU_PORTRAIT + size::S8;
    }
    width += (size::ICON + size::MENU_MARK) * item.marks.len() as f32;
    if !item.beside.is_empty() {
        width += size::S8 + wide(item.beside.clone()).min(most);
    }
    let says = wide(item.right.clone());
    // Why it can't be done isn't cut.
    let says = if item.blocked { says } else { says.min(most) };
    let mut right = says.max(wide(item.widest.into()).min(most));
    if let Some(people) = &item.people {
        let drawn = people.there.min(size::MENU_PEOPLE).saturating_sub(1) as f32;
        let more = People::more(people.there);
        let more = more.map_or(Pixels::ZERO, |more| size::S4 + wide(more.into()));
        right = right.max(size::MENU_SMALL_FACE + size::MENU_SMALL_STEP * drawn + more);
    }
    if right > Pixels::ZERO {
        width += size::S16 + right;
    }
    width
}

/// How big the submenu of an item is with these in it.
fn measure(item: &MenuItem, groups: &[Vec<MenuItem>], window: &Window, cx: &App) -> Size<Pixels> {
    let mut size = measure_groups(groups, window, cx);
    if item.filters {
        size.height += size::MENU_FIELD + size::MENU_LINE;
    }
    size
}

/// How big a menu of these is, with its border.
fn measure_groups(groups: &[Vec<MenuItem>], window: &Window, cx: &App) -> Size<Pixels> {
    let widest = groups.iter().flatten().fold(Pixels::ZERO, |widest, item| {
        widest.max(width(item, size::MENU_RIGHT, window, cx))
    });
    let items = (groups.iter().flatten()).fold(Pixels::ZERO, |all, i| all + i.height());
    let lines = groups.len().saturating_sub(1) as f32;
    let around = (size::MENU_PAD + size::LINE) * 2.;
    area(
        // The icons of both sides, and a little more for rounding.
        (widest + size::MENU_ICONS * 2.).ceil().min(size::MENU_MAX),
        items + (size::MENU_LINE * 2. + size::LINE) * lines + around,
    )
}

/// Where a menu of `size` goes to be whole in `window`, from a point at its
/// top left. If there's no room it's on the other side of it, and above the
/// `row` that ends there.
fn fit(at: Point<Pixels>, row: Pixels, menu: Size<Pixels>, window: Size<Pixels>) -> Bounds<Pixels> {
    let height = menu.height.min(window.height);
    let x = if at.x + menu.width <= window.width {
        at.x
    } else {
        at.x - menu.width
    };
    let x = x.min(window.width - menu.width).max(Pixels::ZERO);
    let above = at.y - row - height;
    let y = if at.y + height > window.height && above >= Pixels::ZERO {
        above
    } else {
        at.y.min(window.height - height).max(Pixels::ZERO)
    };
    Bounds::new(point(x, y), area(menu.width, height))
}

/// Where a submenu goes: right of its menu, or left of it. Its first item is
/// beside `item`, the top of the one it's of and how high that is. With no
/// room on either side it's under that, or over it, and never on it.
fn beside(
    menu: Bounds<Pixels>,
    (item, high): (Pixels, Pixels),
    sub: Size<Pixels>,
    window: Size<Pixels>,
) -> Bounds<Pixels> {
    let (left, right) = (menu.left() - sub.width, menu.right() - size::LINE);
    let x = if right + sub.width <= window.width {
        right
    } else if left + size::LINE >= Pixels::ZERO {
        left + size::LINE
    } else {
        let width = sub.width.min(window.width);
        let x = (menu.left() + size::MENU_ICONS).min(window.width - width);
        let (above, below) = (item, window.height - item - high);
        let (y, height) = if sub.height <= below || below >= above {
            (item + high, sub.height.min(below))
        } else {
            let height = sub.height.min(above);
            (item - height, height)
        };
        return Bounds::new(point(x, y), area(width, height));
    };
    let height = sub.height.min(window.height);
    let y = item - size::MENU_PAD - size::LINE;
    let y = y.min(window.height - height).max(Pixels::ZERO);
    let x = x.min(window.width - sub.width).max(Pixels::ZERO);
    Bounds::new(point(x, y), area(sub.width, height))
}

/// Whether a pointer that went from `from` to `at` gets to `menu` that way.
fn leads_to(from: Point<Pixels>, at: Point<Pixels>, menu: Bounds<Pixels>) -> bool {
    let edge = if menu.left() >= from.x {
        menu.left()
    } else {
        menu.right()
    };
    let (gone, way) = (at.x - from.x, edge - from.x);
    if gone == Pixels::ZERO || (gone > Pixels::ZERO) != (way > Pixels::ZERO) {
        return false;
    }
    let y = from.y + (at.y - from.y) * (way / gone);
    (menu.top()..=menu.bottom()).contains(&y)
}

/// The top of an item in a menu at `menu`.
fn top_of(groups: &[Vec<MenuItem>], item: usize, menu: Bounds<Pixels>) -> Pixels {
    let mut before = item;
    let mut top = menu.top() + size::LINE + size::MENU_PAD;
    for group in groups {
        let above = group.iter().take(before);
        top = above.fold(top, |top, item| top + item.height());
        if before < group.len() {
            break;
        }
        before -= group.len();
        top += size::MENU_LINE * 2. + size::LINE;
    }
    top
}

impl Render for ContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = &self.open else {
            return div();
        };
        let t = tokens(window, cx);
        let room = window.viewport_size();
        let (bounds, there) = open.places(window, cx);
        let sub = open.sub.zip(there).and_then(|((of, lit), there)| {
            let items = open.items();
            let field = items.get(of)?.filters.then_some(open.typed.as_str());
            let listed = open.listed(of);
            Some(self.panel(&listed, there, true, [lit, None], field, &t, window, cx))
        });
        // The item it's of stays lit, wherever the pointer or the keys are.
        let of = open.sub.map(|(of, _)| of);
        let menu = self.panel(
            &open.groups,
            bounds,
            false,
            [open.lit, of],
            None,
            &t,
            window,
            cx,
        );
        // What's under it hears nothing of the pointer: a press beside the
        // menu only closes it.
        let all = div()
            .id("menu-around")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(Self::key_up))
            .relative()
            .w(room.width)
            .h(room.height)
            .occlude()
            .on_any_mouse_down(cx.listener(|menu, _, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                menu.close(window, cx);
            }))
            .child(menu)
            .children(sub);
        let at = point(Pixels::ZERO, Pixels::ZERO);
        div().child(deferred(anchored().position(at).child(all)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    fn item(label: &str) -> MenuItem {
        MenuItem::new(label.to_string(), |_, _| {})
    }

    #[test]
    fn a_submenu_opens_once_the_pointer_rests() {
        // Nothing is open: only an item that opens something waits.
        assert_eq!(wait(None, 0, true, false), Some(OPENS));
        assert_eq!(wait(None, 1, false, false), None);
        // On the item it's of, it stays open.
        assert_eq!(wait(Some(0), 0, true, false), None);
        // On another it gives way, later while the pointer comes nearer.
        assert_eq!(wait(Some(0), 1, false, false), Some(OPENS));
        assert_eq!(wait(Some(0), 1, false, true), Some(RESTS));
        assert_eq!(wait(Some(0), 2, true, true), Some(RESTS));
    }

    #[test]
    fn keys_go_around_and_skip_what_is_disabled() {
        let items = [item("a").disabled(true), item("b"), item("c")];
        let items: Vec<&MenuItem> = items.iter().collect();
        assert_eq!(step(&items, None, true), Some(1));
        assert_eq!(step(&items, None, false), Some(2));
        assert_eq!(step(&items, Some(2), true), Some(1));
        assert_eq!(step(&items, Some(1), false), Some(2));
        assert_eq!(step(&[], None, true), None);
        let none = item("a").disabled(true);
        assert_eq!(step(&[&none], None, true), None);
        // One that says why it can't be picked is said.
        let why = item("a").blocked(Some("No client open"));
        assert_eq!(step(&[&why], None, true), Some(0));
    }

    #[test]
    fn stays_in_the_window() {
        let window = area(px(400.), px(300.));
        let menu = area(px(100.), px(200.));
        let row = |x, y, row| fit(point(px(x), px(y)), px(row), menu, window).origin;
        let at = |x, y| row(x, y, 0.);
        assert_eq!(at(10., 20.), point(px(10.), px(20.)));
        // On the other side of the pointer, and above the row.
        assert_eq!(at(350., 250.), point(px(250.), px(50.)));
        assert_eq!(row(10., 250., 24.), point(px(10.), px(26.)));
        // Up as far as it takes, with no room on either side.
        assert_eq!(at(10., 150.), point(px(10.), px(100.)));
        let tall = area(px(100.), px(900.));
        let tall = fit(point(px(0.), px(50.)), px(0.), tall, window);
        assert_eq!((tall.top(), tall.size.height), (px(0.), px(300.)));
    }

    #[test]
    fn a_submenu_is_beside_its_menu() {
        let window = area(px(400.), px(300.));
        let sub = area(px(120.), px(60.));
        let menu = |x| Bounds::new(point(px(x), px(0.)), area(px(100.), px(100.)));
        let item = (px(50.), px(22.));
        let right = beside(menu(10.), item, sub, window);
        assert_eq!(right.left(), menu(10.).right() - size::LINE);
        let left = beside(menu(290.), item, sub, window);
        assert_eq!(left.right(), menu(290.).left() + size::LINE);
        // No room on either side: under its item, or over it, and no higher
        // than there's room.
        let narrow = area(px(150.), px(300.));
        let at = |y, high| {
            beside(
                menu(10.),
                (px(y), px(22.)),
                area(px(120.), px(high)),
                narrow,
            )
        };
        assert_eq!(
            (at(50., 60.).top(), at(50., 60.).left()),
            (px(72.), px(30.))
        );
        assert_eq!(at(250., 60.).bottom(), px(250.));
        assert_eq!(
            (at(50., 900.).top(), at(50., 900.).bottom()),
            (px(72.), px(300.))
        );
    }

    #[test]
    fn the_way_to_a_submenu_may_cross_other_items() {
        let at = |x, y| point(px(x), px(y));
        let right = Bounds::new(at(100., 0.), area(px(80.), px(70.)));
        assert!(leads_to(at(50., 10.), at(55., 14.), right));
        // Down the menu, past the submenu's end, or away from it.
        assert!(!leads_to(at(50., 10.), at(50., 15.), right));
        assert!(!leads_to(at(50., 10.), at(52., 15.), right));
        assert!(!leads_to(at(50., 10.), at(45., 12.), right));
        let left = Bounds::new(at(-80., 0.), area(px(80.), px(70.)));
        assert!(leads_to(at(50., 10.), at(45., 14.), left));
        assert!(!leads_to(at(50., 10.), at(55., 14.), left));
    }

    fn opened(groups: Groups) -> Open {
        Open {
            make: None,
            face: None,
            by_key: false,
            groups,
            at: point(px(0.), px(0.)),
            row: px(0.),
            slides: false,
            lit: None,
            sub: None,
            held: false,
            alt: false,
            came_from: point(px(0.), px(0.)),
            seen: point(px(0.), px(0.)),
            before: None,
            typed: String::new(),
            is_first: false,
            late: false,
        }
    }

    #[test]
    fn typing_filters_a_long_submenu() {
        let places = vec![
            vec![item("HED-GP").right("System")],
            vec![
                MenuItem::heading("Citadels"),
                item("Example Keepstar").right("Keepstar"),
                item("Gate Watch").right("Astrahus"),
                item("Moon Four").right("Astrahus"),
            ],
        ];
        let long = MenuItem::submenu_of("Set Destination", places).filtered(true);
        let mut open = opened(vec![vec![long, item("Clear Route")]]);
        let press = |open: &mut Open, key: &str| {
            let says = if key == "space" { " " } else { key };
            let keystroke = gpui::Keystroke {
                key: key.to_string(),
                key_char: (says.chars().count() == 1).then(|| says.to_string()),
                ..gpui::Keystroke::default()
            };
            open.types(&KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            })
        };
        let listed = |open: &Open| {
            let groups = open.listed(0);
            let labels = groups.iter().flatten().map(|i| i.label.to_string());
            labels.collect::<Vec<_>>()
        };
        assert!(!press(&mut open, "k"), "no submenu is open");
        open.put_sub(Some((0, Some(1))));
        assert!(!press(&mut open, "space"), "it picks");
        assert_eq!(listed(&open).len(), 5);
        // By type; the first one is lit, and Enter picks it.
        "astra"
            .chars()
            .for_each(|c| assert!(press(&mut open, &c.to_string())));
        assert_eq!(listed(&open), ["Gate Watch", "Moon Four"]);
        assert_eq!(open.sub, Some((0, Some(0))));
        assert!(!open.is_in_sub(), "what EVE answers joins");
        assert!(press(&mut open, "space") && press(&mut open, "m"));
        assert_eq!(listed(&open), ["Moon Four"]);
        assert_eq!(open.sub, Some((0, Some(0))), "Enter picks it");
        press(&mut open, "z");
        assert_eq!(listed(&open), ["Nothing matches."]);
        assert_eq!(open.sub, Some((0, None)));
        assert!(press(&mut open, "backspace"));
        assert_eq!(listed(&open), ["Moon Four"]);
        assert!(!press(&mut open, "down") && !press(&mut open, "enter"));
        open.put_sub(None);
        assert!(open.typed.is_empty());
        // By what it doesn't say, with what's left out still told.
        let places = vec![
            vec![item("Delve Home").right("Home").finds("Keepstar Citadels")],
            vec![item("Moon Four").right("Astrahus")],
            vec![MenuItem::note("2 left out")],
        ];
        let long = MenuItem::submenu_of("Set Destination", places).filtered(true);
        open.groups = vec![vec![long]];
        open.put_sub(Some((0, None)));
        open.typed = "keepstar".into();
        assert_eq!(listed(&open), ["Delve Home", "2 left out"]);
        open.light_found(0);
        assert_eq!(open.sub, Some((0, Some(0))));
        open.typed = "sotiyo".into();
        assert_eq!(listed(&open), ["Nothing matches.", "2 left out"]);
        // A sign alone finds nothing yet, and lights nothing.
        open.typed = "-".into();
        open.light_found(0);
        assert_eq!(listed(&open), ["Delve Home", "Moon Four", "2 left out"]);
        assert_eq!(open.sub, Some((0, None)));
    }

    #[test]
    fn what_joins_leaves_the_first_one_found_lit() {
        let menu = |names: &[&str]| {
            let places = names.iter().map(|name| item(name)).collect();
            vec![vec![
                MenuItem::submenu("Set Destination", places).filtered(true)
            ]]
        };
        let mut open = opened(menu(&["Gate Watch", "Moon Four"]));
        open.put_sub(Some((0, None)));
        open.typed = "ga".into();
        open.light_found(0);
        open.take(menu(&["Gate Camp", "Gate Watch", "Moon Four"]));
        assert!(!open.late);
        assert_eq!(open.listed(0).iter().flatten().count(), 2);
        assert_eq!(open.sub, Some((0, Some(1))));
        // But nothing joins under the pointer.
        open.light(Some(0));
        open.take(menu(&["Gate Watch"]));
        assert!(open.late);
    }

    fn face(name: &str) -> Face {
        Face {
            name: name.to_string().into(),
            more: "".into(),
            hint: "".into(),
            on: true,
            blocked: false,
            picture: None,
            switch: Rc::new(|_, _, _| {}),
            only: None,
        }
    }

    fn row(count: usize) -> MenuItem {
        let each = (1..=count).map(|i| face(&format!("Pilot {i}")));
        let flown = face("Only Pilot 1");
        MenuItem::faces("Characters", face("Everyone"), flown, each.collect())
    }

    #[test]
    fn arrows_go_along_the_characters_and_out_of_them() {
        // Two lines, of 8 and 4, after the two buttons.
        let row = row(12);
        assert_eq!(row.height(), size::MENU_FACE_STEP * 2.);
        let row = row.row().unwrap();
        let steps = |i| ["left", "right", "up", "down"].map(|key| row.step(i, key));
        assert_eq!(steps(0), [None, Some(1), None, Some(10)]);
        assert_eq!(steps(1), [Some(0), Some(2), None, Some(10)]);
        assert_eq!(steps(2), [Some(1), Some(3), None, Some(10)]);
        assert_eq!(steps(9), [Some(8), Some(10), None, Some(13)]);
        assert_eq!(steps(10), [Some(9), Some(11), Some(2), None]);
        assert_eq!(steps(13), [Some(12), Some(13), Some(5), None]);
    }

    #[test]
    fn characters_stay_over_what_is_filtered() {
        let places = |blocked: bool| {
            let first = item("HED-GP").blocked(blocked.then_some("Nobody ticked"));
            let other = item("Gate Watch").right("Astrahus").disabled(blocked);
            let groups = vec![vec![row(2)], vec![first], vec![other]];
            MenuItem::submenu_of("Set Destination", groups).filtered(true)
        };
        let mut open = opened(vec![vec![places(false)]]);
        // Enter is all it takes for the first place.
        open.enter(0);
        assert_eq!((open.sub, open.face), (Some((0, Some(1))), None));
        open.light(Some(0));
        assert_eq!(open.on_face().unwrap().1, 2, "after the buttons");
        // Space ticks, whatever is typed.
        open.typed = "gate".into();
        let space = KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: "space".into(),
                key_char: Some(" ".into()),
                ..gpui::Keystroke::default()
            },
            is_held: false,
            prefer_character_input: false,
        };
        assert!(!open.types(&space));
        let listed = open.listed(0);
        let labels: Vec<_> = listed.iter().flatten().map(|i| i.label.as_ref()).collect();
        assert_eq!(labels, ["Characters", "Gate Watch"]);
        open.light_found(0);
        assert_eq!((open.sub, open.face), (Some((0, Some(1))), None));
        // With nobody ticked the keys begin at the characters.
        open.groups = vec![vec![places(true)]];
        open.typed.clear();
        open.enter(0);
        assert_eq!((open.sub, open.face), (Some((0, Some(0))), Some(2)));
    }

    #[test]
    fn another_character_moves_what_is_there() {
        let rows = |count| rows_in(&vec![vec![MenuItem::submenu("To", vec![row(count)])]], 0);
        assert_ne!(rows(2), rows(3));
        assert_eq!(rows(3), rows(3));
        assert_eq!(People::more(5), None);
        assert_eq!(People::more(12).unwrap(), "+7");
    }

    #[test]
    fn what_comes_while_a_character_is_lit_moves_nothing_and_is_true() {
        let menu = |names: &[(&str, bool)], places: &[(u64, &str)], cant: bool| {
            let each = names.iter().map(|(name, on)| Face {
                on: *on,
                ..face(name)
            });
            let flown = face("Only Ana");
            let row = MenuItem::faces("Characters", face("Everyone"), flown, each.collect());
            let place = |(id, name): &(u64, &str)| item(name).id(*id).disabled(cant);
            let groups = vec![vec![row], places.iter().map(place).collect()];
            let to = MenuItem::submenu_of("Set Destination", groups);
            let clear = item("Clear Route").blocked(cant.then_some("Nobody ticked"));
            vec![vec![to, clear, item("Copy Name")]]
        };
        let two: &[_] = &[(1, "Fort"), (2, "Fort")];
        let mut open = opened(menu(&[("Ana", true), ("Ben", true)], two, false));
        let says = |open: &Open| {
            let listed = open.listed(0);
            let faces = &listed[0][0].row().unwrap().each;
            let faces = faces.iter().map(|f| (f.name.to_string(), f.on));
            let picks = listed[1].iter().map(|i| (i.id.unwrap(), !i.is_passed()));
            (faces.collect::<Vec<_>>(), picks.collect::<Vec<_>>())
        };
        let faces = |ana, ben| vec![("Ana".to_string(), ana), ("Ben".to_string(), ben)];
        // On Ana, as a place and a character come.
        (open.sub, open.face) = (Some((0, Some(0))), Some(2));
        let three: &[_] = &[(3, "Azbel"), (2, "Fort"), (1, "Fort")];
        let news = |ana, ben| [("Cid", true), ("Ana", ana), ("Ben", ben)];
        open.take(menu(&news(false, true), three, false));
        assert!(open.late);
        assert_eq!(
            says(&open),
            (faces(false, true), vec![(1, true), (2, true)])
        );
        // Then on Ben, and nobody is left.
        open.face = Some(3);
        open.take(menu(&news(false, false), three, true));
        assert_eq!(
            says(&open),
            (faces(false, false), vec![(1, false), (2, false)])
        );
        assert!(open.items()[1].blocked, "Clear Route says it, too");
        assert_eq!((open.sub, open.face), (Some((0, Some(0))), Some(3)));
        // An item more under the menu's others waits as well.
        let mut more = menu(&news(true, false), three, false);
        more[0].insert(2, item("Log In on Characters"));
        open.take(more.clone());
        assert_eq!(open.items().len(), 3);
        assert_eq!(says(&open).0, faces(true, false));
        // Out of it, all of it is there.
        open.light(None);
        open.take(more);
        assert!(!open.late && open.items().len() == 4);
        assert_eq!(says(&open).0.len(), 3);
        assert_eq!(open.sub, Some((0, None)), "it stays open");
    }

    #[test]
    fn a_line_between_groups_moves_what_is_under_it() {
        let rows = |groups| rows_in(&vec![vec![MenuItem::submenu_of("To", groups)]], 0);
        let apart = rows(vec![vec![item("a")], vec![item("b")]]);
        let together = rows(vec![vec![item("a"), item("b")]]);
        assert_ne!(apart, together);
        let typed = rows(vec![vec![item("a").right("Azbel"), item("b")]]);
        assert_eq!(together, typed);
    }

    #[test]
    fn a_tooltip_says_what_is_cut_and_more() {
        let plain = item("Example Fort").right("Fortizar");
        assert_eq!(plain.tip(false), None);
        assert_eq!(plain.tip(true).unwrap(), "Example Fort\nFortizar");
        let more = plain.more("2 items");
        assert_eq!(more.tip(false).unwrap(), "Fortizar · 2 items");
        let cut = "Example Fort\nFortizar · 2 items";
        assert_eq!(more.tip(true).unwrap(), cut);
        assert!(more.has("items fort"));
        assert_eq!(item("a").more("Docked").tip(false).unwrap(), "Docked");
    }

    #[test]
    fn checkboxes_and_radio_buttons_are_switched_in_the_menu() {
        let check = |label: &str, on| MenuItem::check(label.to_string(), on, |_, _, _| {});
        let mut open = opened(vec![
            vec![item("a")],
            vec![
                check("b", false),
                MenuItem::submenu("c", vec![check("d", true)]),
            ],
        ]);
        open.sub = Some((2, None));
        fn on(item: &MenuItem) -> bool {
            matches!(item.does, Does::Check(true, _) | Does::Choose(true, _))
        }
        let changes = |open: &mut Open, item, in_sub| {
            let changed = open.switch(item, in_sub).is_some();
            let top = open.items().iter().any(|i| on(i));
            let sub = open.items()[2].inside().into_iter().any(on);
            (changed, top, sub)
        };
        assert_eq!(changes(&mut open, 0, false), (false, false, true));
        assert_eq!(changes(&mut open, 1, false), (true, true, true));
        assert_eq!(changes(&mut open, 1, false), (true, false, true));
        assert_eq!(changes(&mut open, 0, true), (true, false, false));
        assert_eq!(changes(&mut open, 9, false), (false, false, false));
        // Only the others of its group give way, and one stays chosen.
        let radio = |label: &str, on| MenuItem::radio("Order", label.to_string(), on, |_, _| {});
        open.groups = vec![
            vec![radio("a", true), radio("b", false)],
            vec![radio("c", true), check("d", true)],
        ];
        open.sub = None;
        assert!(open.switch(1, false).is_some() && open.switch(1, false).is_none());
        let now: Vec<bool> = open.items().iter().map(|i| on(i)).collect();
        assert_eq!(now, [false, true, true, true]);
    }

    #[test]
    fn items_are_where_they_are_drawn() {
        let groups = vec![vec![item("a"), item("b")], vec![item("c")]];
        let menu = Bounds::new(point(px(0.), px(0.)), area(px(100.), px(100.)));
        let first = size::LINE + size::MENU_PAD;
        assert_eq!(top_of(&groups, 1, menu), first + size::MENU_ITEM);
        let line = size::MENU_LINE * 2. + size::LINE;
        assert_eq!(
            top_of(&groups, 2, menu),
            first + size::MENU_ITEM * 2. + line
        );
        let check = || MenuItem::check("d", true, |_, _, _| {});
        let groups = vec![vec![item("a")], vec![check(), check(), item("e")]];
        assert_eq!(
            top_of(&groups, 3, menu),
            first + size::MENU_ITEM + line + size::MENU_CHECK * 2.
        );
        assert_eq!([0, 1, 3].map(|item| row_of(&groups, item)), [0, 2, 4]);
    }
}
