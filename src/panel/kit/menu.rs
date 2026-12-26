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

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    anchored, deferred, div, img, point, prelude::*, size as area, svg, AnyElement, App, Bounds,
    Context, FocusHandle, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseMoveEvent,
    Pixels, Point, Render, RenderImage, Role, ScrollHandle, SharedString, Size, Subscription, Task,
    Toggled, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{window_paddings, Icon};

use super::layout::Tip as _;
use super::{checkbox, frame, icons, radio};
use crate::panel::theme::{self, color, size, text, tokens};
use crate::panel::tokens::Tokens;

type Pick = Rc<dyn Fn(&mut Window, &mut App)>;
type Switch = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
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
    /// Picks this one alone, in the place of what's at the right.
    only: Option<Pick>,
    /// Typing in its submenu filters it, in a field at the top.
    filters: bool,
    /// What else finds it there, unsaid.
    finds: SharedString,
    /// It's about the whole list, and stays when that's filtered.
    is_note: bool,
    does: Does,
}

/// What a line picks alone, for the ones who want just that.
const ONLY: &str = "Only This";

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

    /// Whether it says all of `words`, in lowercase.
    fn has(&self, words: &[String]) -> bool {
        let says = [&self.label, &self.right, &self.more, &self.finds];
        let says = says.map(|s| s.as_ref()).join(" ").to_lowercase();
        words.iter().all(|word| says.contains(word))
    }

    fn made(label: SharedString, does: Does) -> Self {
        MenuItem {
            label,
            of: None,
            icon: None,
            portrait: None,
            right: SharedString::default(),
            widest: "",
            beside: SharedString::default(),
            marks: Vec::new(),
            more: SharedString::default(),
            blocked: false,
            only: None,
            filters: false,
            finds: SharedString::default(),
            is_note: false,
            does,
        }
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

    /// Room at its right for this, whatever is there now: what's longer is
    /// cut off, and nothing moves when it changes.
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

    /// "Only This" at its right, while it's pointed at.
    pub fn only(mut self, pick: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.only = Some(Rc::new(pick));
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

    fn has_only(&self) -> bool {
        self.only.is_some() && !self.blocked
    }

    fn height(&self) -> Pixels {
        match self.does {
            Does::Check(..) | Does::Choose(..) => size::MENU_CHECK,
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
    /// It's the "Only This" of what's lit in the submenu.
    on_only: bool,
    /// Enter or Space went down in it, and hasn't come up.
    held: bool,
    /// Where the pointer was a few pixels ago: which way it goes.
    came_from: Point<Pixels>,
    /// Where the pointer was last.
    seen: Point<Pixels>,
    /// What had the keyboard.
    before: Option<FocusHandle>,
    /// What was typed to filter the submenu that's open.
    typed: String,
    /// There's something new for the submenu, which waits for the pointer and
    /// the keys to leave it: nothing is to move under them.
    late: bool,
}

impl Open {
    fn items(&self) -> Vec<&MenuItem> {
        self.groups.iter().flatten().collect()
    }

    /// What the submenu of this item lists, of what's typed.
    fn listed(&self, of: usize) -> Groups {
        let groups = self.items().get(of).map(|item| item.groups().to_vec());
        let groups = groups.unwrap_or_default();
        let words: Vec<String> = (self.typed.split_whitespace())
            .map(str::to_lowercase)
            .collect();
        if words.is_empty() {
            return groups;
        }
        let (notes, items): (Vec<_>, Vec<_>) = (groups.into_iter().flatten())
            .filter(|i| i.is_note || !matches!(i.does, Does::Heading))
            .partition(|i| i.is_note);
        let mut found: Vec<MenuItem> = items.into_iter().filter(|i| i.has(&words)).collect();
        if found.is_empty() {
            found.push(MenuItem::heading("Nothing matches."));
        }
        without_empty(vec![found, notes])
    }

    /// Another submenu, or none, has nothing typed.
    fn put_sub(&mut self, sub: Option<(usize, Option<usize>)>) {
        if sub.map(|(of, _)| of) != self.sub.map(|(of, _)| of) {
            self.typed.clear();
        }
        self.sub = sub;
    }

    /// Whether a key is for the field of the submenu that's open, and what
    /// it says then. The only one left is lit, for Enter to pick.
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
            ("space", _) if self.typed.is_empty() => return false,
            (_, Some(says)) if !says.is_empty() && !says.contains(char::is_control) => {
                self.typed.push_str(says);
            }
            _ => return false,
        }
        self.light_only(of);
        true
    }

    fn light_only(&mut self, of: usize) {
        let listed = self.listed(of);
        let mut items = listed.iter().flatten().filter(|i| !i.is_passed());
        let only =
            !self.typed.trim().is_empty() && items.next().is_some() && items.next().is_none();
        self.sub = Some((of, only.then_some(0)));
        self.on_only = false;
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
    _active: Subscription,
}

impl ContextMenu {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ContextMenu {
            open: None,
            focus: cx.focus_handle(),
            waits: None,
            scroll: ScrollHandle::new(),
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
            let count = open.items().len();
            let new = without_empty(make(cx));
            let in_it = open.sub.filter(|(_, lit)| lit.is_some());
            open.late = in_it.is_some_and(|(of, _)| rows_in(&open.groups, of) != rows_in(&new, of));
            if open.late {
                return;
            }
            open.groups = new;
            if open.items().len() != count {
                (open.lit, open.on_only) = (None, false);
                open.put_sub(None);
            }
            if let Some((of, lit)) = open.sub {
                if !open.items()[of].filters {
                    open.typed.clear();
                } else if lit.is_none() {
                    open.light_only(of);
                }
            }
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
            on_only: false,
            held: false,
            came_from: at,
            seen: window.mouse_position(),
            before,
            typed: String::new(),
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
        if open.is_some_and(|o| o.late && o.sub.is_none_or(|(_, lit)| lit.is_none())) {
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
            Some(Does::Nothing | Does::Heading) | None => {}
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

    /// The "Only This" of an item in the submenu.
    fn pick_only(&mut self, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let listed = open.sub.map(|(of, _)| open.listed(of)).unwrap_or_default();
        let of = listed.into_iter().flatten().nth(item);
        if let Some(only) = of.filter(|i| i.has_only()).and_then(|i| i.only) {
            self.change(only, window, cx);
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
        let was = (open.lit, open.sub, open.on_only);
        open.on_only = false;
        let from = open.came_from;
        let far = (at - from).magnitude() >= f64::from(size::S4);
        if far {
            open.came_from = at;
        }
        let wait = if in_sub {
            if let Some((of, _)) = open.sub {
                (open.lit, open.sub) = (Some(of), Some((of, Some(item))));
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
                open.light_only(item);
            }
            let items = open.items();
            let opens = items.get(item).is_some_and(|i| !i.inside().is_empty());
            wait(sub, item, opens, on_its_way)
        };
        if was != (open.lit, open.sub, open.on_only) {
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
            if open.late {
                open.sub = open.sub.map(|(of, _)| (of, None));
            }
            self.scroll.set_offset(Point::default());
            self.catch_up(cx);
            return cx.notify();
        }
        let presses = frame::is_press(ev);
        if !presses || !ev.is_held {
            open.held = presses;
        }
        let listed = open.sub.map(|(of, _)| open.listed(of)).unwrap_or_default();
        let inside: Vec<&MenuItem> = listed.iter().flatten().collect();
        let filters = (open.sub).is_some_and(|(of, _)| open.items()[of].filters);
        match ev.keystroke.key.as_str() {
            key @ ("down" | "up") => {
                let down = key == "down";
                // In the submenu once something is lit there.
                match open.sub {
                    Some((of, Some(lit))) => {
                        let to = step(&inside, Some(lit), down);
                        if let Some(to) = to {
                            self.scroll.scroll_to_item(row_of(&listed, to));
                        }
                        open.sub = Some((of, to));
                    }
                    // The keys are in its field already.
                    Some((of, None)) if filters => {
                        let to = step(&inside, None, down);
                        if let Some(to) = to {
                            self.scroll.scroll_to_item(row_of(&listed, to));
                        }
                        open.sub = Some((of, to));
                    }
                    _ => {
                        open.lit = step(&open.items(), open.lit, down);
                        open.put_sub(None);
                    }
                }
                open.on_only = false;
            }
            // On what's lit there: nothing opens from it.
            "right" if open.sub.is_some_and(|(_, lit)| lit.is_some()) => {
                let lit = open.sub.and_then(|(_, lit)| inside.get(lit?));
                open.on_only = lit.is_some_and(|i| i.has_only());
            }
            "right" => {
                self.scroll.set_offset(Point::default());
                let items = open.items();
                let opens = open.lit.filter(|i| !items[*i].inside().is_empty());
                if let Some(of) = opens {
                    let listed = open.listed(of);
                    let inside: Vec<&MenuItem> = listed.iter().flatten().collect();
                    let first = step(&inside, None, true);
                    open.put_sub(Some((of, first)));
                }
            }
            "left" if open.on_only => open.on_only = false,
            "left" => open.put_sub(None),
            "escape" if !open.typed.is_empty() => {
                open.typed.clear();
                open.sub = open.sub.map(|(of, _)| (of, None));
            }
            "escape" if open.sub.is_some() => {
                open.on_only = false;
                open.put_sub(None);
            }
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
            (Some((_, Some(lit))), _) if open.on_only => self.pick_only(lit, window, cx),
            (Some((_, Some(lit))), _) => self.pick(lit, true, window, cx),
            (_, Some(lit)) => match open.items()[lit].inside().is_empty() {
                true => self.pick(lit, false, window, cx),
                false => {
                    self.scroll.set_offset(Point::default());
                    open.put_sub(Some((lit, None)));
                    let listed = open.listed(lit);
                    let inside: Vec<&MenuItem> = listed.iter().flatten().collect();
                    open.sub = Some((lit, step(&inside, None, true)));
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
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                let line = div().h(size::LINE).bg(color(t.divider));
                let line = div().px(size::MENU_PAD).py(size::MENU_LINE).child(line);
                children.push(line.into_any_element());
            }
            for item in group {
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
            .when(field.is_some(), |d| d.pt_0())
            .children(children);
        let field = field.map(|typed| {
            let says = match typed.is_empty() {
                true => div().text_color(color(t.text_secondary)).child("Filter"),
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
                .aria_label(format!("Filter: {typed}"))
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .h(size::MENU_FIELD)
                .mt(size::MENU_PAD)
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
        let on_only = in_sub && lit && self.open.as_ref().is_some_and(|open| open.on_only);
        let opens = !item.inside().is_empty();
        // By the keyboard, which is in the submenu once something is lit there.
        let held = self.open.as_ref().is_some_and(|open| {
            let sub_lit = open.sub.is_some_and(|(_, lit)| lit.is_some());
            open.held && lit && sub_lit == in_sub
        });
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
        let said = match &item.of {
            Some(of) => format!("{of}: {}", item.label).into(),
            None => item.label.clone(),
        };
        let said: SharedString = match (on_only, item.right.is_empty()) {
            (true, _) => format!("{ONLY}: {}", item.label).into(),
            (_, true) => said,
            (_, false) => format!("{said}, {}", item.right).into(),
        };
        let said: SharedString = match item.more.is_empty() || on_only {
            true => said,
            false => format!("{said}, {}", item.more).into(),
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
        // On the line pointed at, in the place of what's said there.
        let only = (in_sub && lit && item.has_only()).then(|| {
            div()
                .id(("only", index))
                .flex()
                .items_center()
                .h_full()
                .px(size::S8)
                .mr(-size::S8)
                .when(on_only, |d| d.bg(color(t.selected)))
                .hover(|s| s.bg(color(t.selected)))
                .active(|s| s.bg(color(t.pressed)))
                .on_click(cx.listener(move |menu, _, window, cx| {
                    cx.stop_propagation();
                    menu.pick_only(index, window, cx);
                }))
                .child(ONLY)
        });
        let ink = match on_it {
            true => t.text,
            false => t.on_menu().text_secondary,
        };
        let right = match only {
            Some(only) => Some(div().flex().flex_none().h_full().child(only)),
            None if item.right.is_empty() => None,
            None => {
                let says = div().min_w_0().truncate().child(item.right.clone());
                let mut right = div().flex().min_w(size::MENU_RIGHT_MIN);
                // The name is what it's about: this gives way first.
                right.style().flex_shrink = Some(match item.beside.is_empty() {
                    true => 1000.,
                    false => 0.,
                });
                Some(right.text_color(color(ink)).child(says))
            }
        };
        let right = right.map(|d| {
            d.items_center()
                .justify_end()
                .ml(size::S16)
                .max_w(size::MENU_RIGHT)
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
                    .child(div().min_w_0().truncate().child(item.label.clone()))
                    .children(beside)
                    .children(marks),
            )
            .children(right)
            .when(opens, |d| {
                d.child(Icon::new(icons::SUBMENU).size(size::ICON).flex_none())
            })
            .into_any_element()
    }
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
    let labels = |group: &Vec<MenuItem>| group.iter().map(|i| i.label.clone()).collect();
    groups.iter().map(labels).collect()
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
    let mut width = wide(item.label.clone());
    if item.portrait.is_some() {
        width += size::MENU_PORTRAIT + size::S8;
    }
    width += (size::ICON + size::MENU_MARK) * item.marks.len() as f32;
    if !item.beside.is_empty() {
        width += size::S8 + wide(item.beside.clone()).min(most);
    }
    let right = match item.widest {
        "" => item.right.clone(),
        widest => widest.into(),
    };
    if !right.is_empty() {
        width += size::S16 + wide(right).min(most);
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
            on_only: false,
            groups,
            at: point(px(0.), px(0.)),
            row: px(0.),
            slides: false,
            lit: None,
            sub: None,
            held: false,
            came_from: point(px(0.), px(0.)),
            seen: point(px(0.), px(0.)),
            before: None,
            typed: String::new(),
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
        // By type; several left, so none is lit.
        "astra"
            .chars()
            .for_each(|c| assert!(press(&mut open, &c.to_string())));
        assert_eq!(listed(&open), ["Gate Watch", "Moon Four"]);
        assert_eq!(open.sub, Some((0, None)));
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
        open.light_only(0);
        assert_eq!(open.sub, Some((0, Some(0))));
        open.typed = "sotiyo".into();
        assert_eq!(listed(&open), ["Nothing matches.", "2 left out"]);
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
        assert!(more.has(&["items".into(), "fort".into()]));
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
