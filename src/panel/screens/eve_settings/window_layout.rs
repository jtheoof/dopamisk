//! Where a character's windows are in the game, on a small copy of its
//! screen: they're dragged and resized there, then saved for it and for
//! others. What's read and written is `eve_settings::windows`'.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    deferred, point, px, size as sized, Bounds, CursorStyle, FocusHandle, Focusable as _,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollHandle,
};

use gpui_component::live_region::LiveRegion;

use super::layout_draft::{self, Draft};
use super::*;
use crate::eve_settings::edit;
use crate::eve_settings::windows::{self, drag, Grip, Layout, Lines, Place, Rect, Win};
use crate::panel::kit::{
    search, set_text, Checkbox, InputEvent, InputState, Radios, StepAction, TextInput, Truncated,
};

/// In the list of all windows.
const NOTHING: &str = "Nothing matches.";

/// How near a line a dragged window snaps to it, on the small screen.
const SNAP: f32 = 6.0;
const FIELDS: [&str; 4] = ["X", "Y", "Width", "Height"];

struct Drag {
    id: String,
    grip: Grip,
    from: Rect,
    at: Point<Pixels>,
    before: Layout,
}

pub struct WindowLayout {
    files: Entity<Files>,
    shared: Shared,
    /// The character's shown.
    draft: Option<Draft>,
    /// Others with changes that aren't saved.
    kept: Vec<Draft>,
    /// The file being picked and read, and the revision it's read at.
    reading: Option<(PathBuf, u64)>,
    docked: bool,
    snap: bool,
    selected: Option<String>,
    drag: Option<Drag>,
    /// Where the canvas is.
    room: Rc<Cell<Bounds<Pixels>>>,
    fields: [Entity<InputState>; 4],
    /// The window whose number is typed in: another may be picked by the time
    /// the field says so.
    typing: Option<(PathBuf, String)>,
    search: Entity<InputState>,
    list_open: bool,
    /// The window that Enter picks in that list.
    lit: Option<String>,
    list_scroll: ScrollHandle,
    others_open: bool,
    /// The button of either that the pointer is on: a press there isn't one
    /// beside what's open.
    on_button: Option<&'static str>,
    /// The file whose changes are being saved.
    saving: Option<PathBuf>,
    ship_names: Entity<ship_names::ShipNames>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Page for WindowLayout {
    const TITLE: &'static str = "Window Layout";
    const ORDER: u8 = 20;
    const WHO: Option<Who> = Some(Who::Character);

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = FIELDS.map(|_| cx.new(|cx| InputState::new(window, cx)));
        let search = cx.new(|cx| InputState::new(window, cx));
        let mut subs = vec![
            cx.observe(files, |this, _, cx| this.read(cx)),
            cx.subscribe_in(&search, window, |this, _, ev, window, cx| match ev {
                InputEvent::Change => this.light_found(cx),
                InputEvent::PressEnter { .. } => {
                    if let Some(id) = this.lit.clone() {
                        this.pick_listed(&id, window, cx);
                    }
                }
                _ => {}
            }),
        ];
        for (i, field) in fields.iter().enumerate() {
            subs.push(cx.subscribe(field, move |this, field, ev, cx| match ev {
                InputEvent::Focus => {
                    let file = this.draft.as_ref().map(|d| d.file.clone());
                    this.typing = file.zip(this.selected.clone());
                }
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let typed = field.read(cx).value().trim().parse::<i32>();
                    match (typed, this.typing.clone()) {
                        (Ok(n), Some((file, id)))
                            if this.draft.as_ref().is_some_and(|d| d.file == file) =>
                        {
                            this.set_number(&id, i, n, cx)
                        }
                        // Back to what it was.
                        _ => cx.notify(),
                    }
                }
                _ => {}
            }));
        }
        let mut this = WindowLayout {
            files: files.clone(),
            shared: shared.clone(),
            draft: None,
            kept: Vec::new(),
            reading: None,
            docked: false,
            snap: true,
            selected: None,
            drag: None,
            room: Rc::default(),
            fields,
            typing: None,
            search,
            list_open: false,
            lit: None,
            list_scroll: ScrollHandle::new(),
            others_open: false,
            on_button: None,
            saving: None,
            ship_names: cx.new(|cx| ship_names::ShipNames::new(files, cx)),
            focus: cx.focus_handle().tab_stop(true),
            _subs: subs,
        };
        this.read(cx);
        this
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let changed = self.changed();
        let characters = self.files.read(cx).owners(Who::Character);
        layout_draft::says(&changed, characters)
    }

    fn saves(&self, cx: &App) -> Vec<Save> {
        let characters = self.files.read(cx).owners(Who::Character);
        (self.changed().into_iter())
            .map(|draft| draft.save(characters))
            .collect()
    }
}

impl WindowLayout {
    fn layout(&self) -> Option<&Layout> {
        self.draft.as_ref()?.layout.as_ref()
    }

    fn layout_mut(&mut self) -> Option<&mut Layout> {
        self.draft.as_mut()?.layout.as_mut()
    }

    /// Read the layout of the character picked, and of those with changes,
    /// unless they're here already.
    fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.end_save(cx);
        let files = self.files.read(cx);
        let Some(owner) = files.picked(Who::Character) else {
            return;
        };
        let (picked, revision) = (owner.file.clone(), files.revision);
        let characters = files.owners(Who::Character);
        (self.kept).retain(|d| characters.iter().any(|o| o.file == d.file));
        if let Some(at) = self.kept.iter().position(|d| d.file == picked) {
            let draft = self.kept.remove(at);
            self.show(draft);
        }
        let mine = self.draft.iter().filter(|d| d.file == picked);
        let here: Vec<&Draft> = mine.chain(&self.kept).collect();
        let old = here.iter().filter(|d| d.revision != revision);
        let mut paths: Vec<PathBuf> = old.map(|d| d.file.clone()).collect();
        if !here.iter().any(|d| d.file == picked) {
            paths.push(picked.clone());
        }
        if paths.is_empty() {
            self.reading = None;
            return;
        }
        let wanted = (picked, revision);
        if self.reading.as_ref() == Some(&wanted) {
            return;
        }
        self.reading = Some(wanted.clone());
        let task = cx.background_spawn(async move {
            let read = |path: &PathBuf| windows::read(&edit::read(path)?);
            let read = |path: PathBuf| (read(&path), path);
            paths.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let all = task.await;
            let _ = this.update(cx, |this, cx| {
                // Another was picked meanwhile.
                if this.reading.as_ref() == Some(&wanted) {
                    this.reading = None;
                    for (layout, file) in all {
                        this.take(file, revision, layout);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Once it's saved for the others, that's no change any more.
    fn end_save(&mut self, cx: &App) {
        let files = self.files.read(cx);
        if files.writing.is_some() {
            return;
        }
        let Some(saved) = self.saving.take() else {
            return;
        };
        if matches!(files.result, Some(Ok(_))) {
            let all = self.draft.iter_mut().chain(&mut self.kept);
            for draft in all.filter(|d| d.file == saved) {
                draft.others.clear();
            }
        }
    }

    fn take(&mut self, file: PathBuf, revision: u64, read: Result<Layout, String>) {
        if let Some(draft) = self.draft.as_mut().filter(|d| d.file == file) {
            if draft.take(revision, read) {
                self.drag = None;
            }
        } else if let Some(at) = self.kept.iter().position(|d| d.file == file) {
            self.kept[at].take(revision, read);
            if !self.kept[at].is_changed() {
                self.kept.remove(at);
            }
        } else {
            self.show(Draft::new(file, revision, read));
        }
    }

    /// Show another character's. The one before is kept if it has changes.
    fn show(&mut self, draft: Draft) {
        self.end_drag();
        let has = |id: &String| draft.layout.as_ref().is_some_and(|l| l.get(id).is_some());
        self.selected = self.selected.take().filter(has);
        let before = self.draft.replace(draft);
        self.kept.extend(before.filter(Draft::is_changed));
    }

    /// Those with changes. The ones that are saved for others are first, for
    /// a change to one of those to win.
    fn changed(&self) -> Vec<&Draft> {
        let all = self.draft.iter().chain(&self.kept);
        let mut changed: Vec<&Draft> = all.filter(|d| d.is_changed()).collect();
        changed.sort_by_key(|d| d.others.is_empty());
        changed
    }

    /// Make a change that can be taken back.
    fn change(&mut self, change: impl FnOnce(&mut Layout), cx: &mut Context<Self>) {
        let Some(draft) = &mut self.draft else { return };
        let Some(layout) = &mut draft.layout else {
            return;
        };
        let before = layout.clone();
        change(layout);
        if *layout != before {
            draft.keep(before);
        }
        cx.notify();
    }

    fn step_back(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.draft else { return };
        if let Some(before) = draft.steps.pop() {
            draft.layout = Some(before);
            cx.notify();
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            draft.cancel();
        }
        cx.notify();
    }

    fn picked(&self) -> Option<&Win> {
        self.layout()?.get(self.selected.as_ref()?)
    }

    fn set_number(&mut self, id: &str, field: usize, n: i32, cx: &mut Context<Self>) {
        let win = self.layout().and_then(|l| l.get(id));
        let Some(mut r) = win.map(|w| w.rect) else {
            return;
        };
        let was = [r.x, r.y, r.w, r.h][field];
        if n == was {
            return cx.notify();
        }
        self.change(
            |layout| {
                let ((left, right), bottom) = (layout.room(), layout.screen.1);
                match field {
                    0 => r.x = n.min(right - r.w).max(left),
                    1 => r.y = n.min(bottom - r.h).max(0),
                    2 => r.w = n.min(right - r.x).max(windows::MIN.0),
                    _ => r.h = n.min(bottom - r.y).max(windows::MIN.1),
                }
                layout.set_rect(id, r);
            },
            cx,
        );
    }

    fn set_flag(&mut self, set: fn(&mut Win, bool), on: bool, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        self.change(
            |layout| {
                if let Some(w) = layout.windows.iter_mut().find(|w| w.id == id) {
                    set(w, on);
                }
            },
            cx,
        );
    }

    /// Whether it's drawn: what's open and seen here, and what's picked.
    fn is_drawn(&self, w: &Win) -> bool {
        self.selected.as_ref() == Some(&w.id) || (w.open && !w.unknown && self.is_here(w))
    }

    fn is_here(&self, w: &Win) -> bool {
        match w.place {
            Place::Anywhere => true,
            Place::Space => !self.docked,
            Place::Docked => self.docked,
        }
    }

    /// What it's called; of a stack, the tabs seen here.
    fn names_here(&self, w: &Win) -> Vec<String> {
        if !w.is_stack() {
            return vec![w.name.clone()];
        }
        let here = |id: &str| match windows::place_of(id) {
            Place::Anywhere => true,
            Place::Space => !self.docked,
            Place::Docked => self.docked,
        };
        let tabs = w.tabs.iter().filter(|(id, _)| here(id));
        tabs.map(|(_, name)| name.clone()).collect()
    }

    /// Pixels of the canvas for one of the screen, and where the small
    /// screen is on it.
    fn scale(&self) -> Option<(f32, Point<Pixels>)> {
        let screen = self.layout()?.screen;
        let room = self.room.get().size;
        let scale =
            (f32::from(room.width) / screen.0 as f32).min(f32::from(room.height) / screen.1 as f32);
        if scale <= 0.0 {
            return None;
        }
        let left = (room.width - px(screen.0 as f32 * scale)) / 2.;
        Some((scale, point(left, Pixels::ZERO)))
    }

    fn start(&mut self, id: &str, grip: Grip, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(layout) = self.layout() else {
            return;
        };
        let Some(from) = layout.get(id).map(|w| w.rect) else {
            return;
        };
        self.drag = Some(Drag {
            id: id.to_string(),
            grip,
            from,
            at: ev.position,
            before: layout.clone(),
        });
        self.selected = Some(id.to_string());
        cx.notify();
    }

    fn dragged(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (Some((scale, _)), Some(held)) = (self.scale(), &self.drag) else {
            return;
        };
        // Let go of outside the window.
        if ev.pressed_button != Some(MouseButton::Left) {
            return self.let_go(cx);
        }
        let by = |d: Pixels| (f32::from(d) / scale).round() as i32;
        let by = (by(ev.position.x - held.at.x), by(ev.position.y - held.at.y));
        let snaps = self.snap && !ev.modifiers.alt;
        let reach = if snaps { (SNAP / scale) as i32 } else { -1 };
        let others = (held.before.windows.iter())
            .filter(|w| w.id != held.id && self.is_drawn(w))
            .map(|w| w.rect);
        let lines = Lines::new(&held.before, others);
        let to = drag(&held.before, held.from, held.grip, by, &lines, reach);
        let id = held.id.clone();
        if let Some(layout) = self.layout_mut() {
            if layout.get(&id).is_some_and(|w| w.rect != to) {
                layout.set_rect(&id, to);
                cx.notify();
            }
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            self.end_drag();
            cx.notify();
        }
    }

    fn end_drag(&mut self) {
        let Some(held) = self.drag.take() else { return };
        if let Some(draft) = &mut self.draft {
            if draft.layout.as_ref() != Some(&held.before) {
                draft.keep(held.before);
            }
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let (key, held) = (ev.keystroke.key.as_str(), &ev.keystroke.modifiers);
        if held.control && key == "z" {
            cx.stop_propagation();
            return self.step_back(cx);
        }
        if held.control || held.alt || held.platform {
            return;
        }
        let step = if held.shift { 10 } else { 1 };
        let (field, by) = match key {
            "left" => (0, -step),
            "right" => (0, step),
            "up" => (1, -step),
            "down" => (1, step),
            "escape" => {
                match self.drag.take() {
                    Some(held) => {
                        if let Some(layout) = self.layout_mut() {
                            *layout = held.before;
                        }
                    }
                    None => self.selected = None,
                }
                cx.stop_propagation();
                return cx.notify();
            }
            _ => return,
        };
        cx.stop_propagation();
        self.nudge(field, by, cx);
    }

    fn nudge(&mut self, field: usize, by: i32, cx: &mut Context<Self>) {
        if let Some((id, r)) = self.picked().map(|w| (w.id.clone(), w.rect)) {
            self.set_number(&id, field, [r.x, r.y, r.w, r.h][field] + by, cx);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let files = self.files.read(cx);
        let Some(draft) = self.draft.as_ref().filter(|_| files.can_write()) else {
            return;
        };
        let characters = files.owners(Who::Character);
        let done = match draft.other_files(characters).len() {
            0 => "Window layout saved.".to_string(),
            1 => "Window layout saved, for another character too.".into(),
            n => format!("Window layout saved, for {n} other characters too."),
        };
        let save = draft.save(characters);
        self.saving = Some(draft.file.clone());
        self.others_open = false;
        (self.files).update(cx, |f, cx| f.write(save.reason, done, save.make, cx));
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let numbers = self
            .picked()
            .map(|w| [w.rect.x, w.rect.y, w.rect.w, w.rect.h]);
        for (i, field) in self.fields.iter().enumerate() {
            use gpui::Focusable as _;
            let typing = field.read(cx).focus_handle(cx).is_focused(window);
            if let Some(n) = numbers.filter(|_| !typing) {
                set_text(field, &n[i].to_string(), window, cx);
            }
        }
    }

    /// One on the small screen.
    fn win(&self, w: &Win, scale: f32, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = tokens(window, cx);
        let is_picked = self.selected.as_ref() == Some(&w.id);
        let (r, on) = (w.rect, |n: i32| px(n as f32 * scale));
        let tabs = self.names_here(w);
        let title = div()
            .flex()
            .gap(size::S8)
            .px(size::S4)
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(color(if is_picked {
                t.primary_fill
            } else {
                t.section_bar
            }))
            .text_size(text::DETAIL)
            .children(tabs.into_iter().enumerate().map(|(i, name)| {
                let ink = if i == 0 {
                    t.text_strong
                } else {
                    t.text_secondary
                };
                div().flex_none().text_color(color(ink)).child(name)
            }));
        let id = w.id.clone();
        let body = div()
            .size_full()
            .overflow_hidden()
            .border(size::LINE)
            .border_color(color(match is_picked {
                true => t.border_primary,
                false => t.checkbox_border,
            }))
            .bg(color(if is_picked { t.selected } else { t.surface }))
            .cursor(CursorStyle::PointingHand)
            .child(title)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, window, cx| {
                    window.focus(&this.focus, cx);
                    this.start(&id, (0, 0), ev, cx);
                    cx.stop_propagation();
                }),
            );
        let grips = is_picked.then(|| self.grips(w, sized(on(r.w), on(r.h)), window, cx));
        div()
            .absolute()
            .left(on(r.x))
            .top(on(r.y))
            .w(on(r.w))
            .h(on(r.h))
            .child(body)
            .children(grips.into_iter().flatten())
    }

    fn grips(
        &self,
        w: &Win,
        room: gpui::Size<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Div> {
        let t = tokens(window, cx);
        let ends = [-1, 0, 1];
        let all = ends.into_iter().flat_map(|x| ends.map(|y| (x, y)));
        let grips: Vec<Grip> = all.filter(|g| *g != (0, 0)).collect();
        (grips.into_iter())
            .map(|grip: Grip| {
                let at = |end: i8, side: Pixels| {
                    side * ((end + 1) as f32 / 2.) - size::LAYOUT_HANDLE / 2.
                };
                let id = w.id.clone();
                div()
                    .absolute()
                    .left(at(grip.0, room.width))
                    .top(at(grip.1, room.height))
                    .size(size::LAYOUT_HANDLE)
                    .bg(color(t.primary))
                    .cursor(match grip {
                        (0, _) => CursorStyle::ResizeUpDown,
                        (_, 0) => CursorStyle::ResizeLeftRight,
                        (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
                        _ => CursorStyle::ResizeUpRightDownLeft,
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev, window, cx| {
                            window.focus(&this.focus, cx);
                            this.start(&id, grip, ev, cx);
                            cx.stop_propagation();
                        }),
                    )
            })
            .collect()
    }

    /// The lines what's dragged has snapped to, and its numbers.
    fn guides(&self, scale: f32, window: &Window, cx: &App) -> Vec<gpui::Div> {
        let (Some(held), Some(layout)) = (&self.drag, self.layout()) else {
            return Vec::new();
        };
        let Some(r) = layout.get(&held.id).map(|w| w.rect) else {
            return Vec::new();
        };
        if r == held.from {
            return Vec::new();
        }
        let t = tokens(window, cx);
        let on = |n: i32| px(n as f32 * scale);
        let others = (layout.windows.iter())
            .filter(|w| w.id != held.id && self.is_drawn(w))
            .map(|w| w.rect);
        let lines = Lines::new(layout, others);
        let line = || div().absolute().bg(color(t.primary));
        let mut out = Vec::new();
        if self.snap {
            let across = [(r.x, held.grip.0 <= 0), (r.right(), held.grip.0 >= 0)];
            for (x, moves) in across {
                if moves && lines.xs.contains(&x) {
                    out.push(line().left(on(x)).top_0().bottom_0().w(size::LINE));
                }
            }
            let down = [(r.y, held.grip.1 <= 0), (r.bottom(), held.grip.1 >= 0)];
            for (y, moves) in down {
                if moves && lines.ys.contains(&y) {
                    out.push(line().top(on(y)).left_0().right_0().h(size::LINE));
                }
            }
        }
        let says = format!("{}, {}   {} × {}", r.x, r.y, r.w, r.h);
        out.push(
            div()
                .absolute()
                .left(on(r.x) + size::S4)
                .top(on(r.y) + size::S24)
                .px(size::S8)
                .py(size::S2)
                .bg(color(t.surface_tooltip))
                .border(size::LINE)
                .border_color(color(t.border_field))
                .text_size(text::DETAIL)
                .text_color(color(t.text))
                .whitespace_nowrap()
                .child(says),
        );
        out
    }

    fn canvas(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let (view, room) = (cx.entity_id(), self.room.clone());
        let measure = gpui::canvas(
            move |bounds, _, cx| {
                if room.replace(bounds) != bounds {
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        );
        let screen = self.scale().zip(self.layout());
        let screen = screen.map(|((scale, at), layout)| {
            let mut shown: Vec<&Win> = layout.windows.iter().filter(|w| self.is_drawn(w)).collect();
            // The small ones over the big ones, and the one picked over all.
            shown.sort_by_key(|w| {
                let picked = self.selected.as_ref() == Some(&w.id);
                (picked, -i64::from(w.rect.w) * i64::from(w.rect.h))
            });
            let on = |n: i32| px(n as f32 * scale);
            let neocom = div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(on(layout.neocom.width))
                .bg(color(t.surface_raised))
                .map(|d| match layout.neocom.right {
                    true => d.right_0(),
                    false => d.left_0(),
                });
            let wins: Vec<_> = (shown.into_iter())
                .map(|w| self.win(w, scale, window, cx))
                .collect();
            div()
                .absolute()
                .left(at.x)
                .top(at.y)
                .w(on(layout.screen.0))
                .h(on(layout.screen.1))
                .bg(color(t.map_background))
                .border(size::LINE)
                .border_color(color(t.border_field))
                .child(neocom)
                .children(wins)
                .children(self.guides(scale, window, cx))
        });
        let ring = frame::shows_ring(&self.focus, window);
        div()
            .id("canvas")
            .relative()
            .flex_1()
            .min_h_0()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev, _, cx| this.key(ev, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.selected = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev, _, cx| this.dragged(ev, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.let_go(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.let_go(cx)),
            )
            .child(measure.absolute().size_full())
            .children(screen)
            .when(ring, |d| {
                d.child(frame::inner_focus_ring(color(t.border_primary)))
            })
    }

    /// Around a button that opens a box, and closes it.
    fn opener(&self, id: &'static str, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        // The one it left may say so after the one it's on now.
        let over = cx.listener(move |this, on: &bool, _, _| match on {
            true => this.on_button = Some(id),
            false if this.on_button == Some(id) => this.on_button = None,
            false => {}
        });
        div().id(id).on_hover(over)
    }

    /// A box that's open over the page.
    fn popup(&self, window: &Window, cx: &App) -> gpui::Div {
        let t = tokens(window, cx);
        div()
            .absolute()
            .right_0()
            .w(size::CHECK_LIST)
            .occlude()
            .bg(color(t.surface_popup))
            .border(size::LINE)
            .border_color(color(t.border_popup))
    }

    /// The windows with what's typed in their name or a tab's, in the list's
    /// groups.
    fn listed(&self, cx: &App) -> Vec<(&'static str, Vec<&Win>)> {
        let typed = self.search.read(cx).value();
        let found = |w: &&Win| {
            let tabs = w.tabs.iter().map(|(_, name)| name.as_str());
            let says: Vec<&str> = tabs.chain([w.name.as_str()]).collect();
            search::finds(&says, &typed)
        };
        let all = self.layout().into_iter().flat_map(|l| &l.windows);
        let all: Vec<&Win> = all.filter(found).collect();
        let group = |title: &'static str, its: fn(&Win) -> bool| {
            let its: Vec<&Win> = all.iter().copied().filter(|w| its(w)).collect();
            (title, its)
        };
        let groups = [
            group("Open", |w| w.open && !w.unknown),
            group("Closed", |w| !w.open && !w.unknown),
            group("Others", |w| w.unknown),
        ];
        let groups = groups.into_iter().filter(|(_, its)| !its.is_empty());
        groups.collect()
    }

    /// The first one that was found, or with nothing typed the one picked.
    fn light_found(&mut self, cx: &mut Context<Self>) {
        let typed = search::asks(&self.search.read(cx).value());
        self.lit = match typed {
            true => (self.listed(cx).first()).map(|(_, its)| its[0].id.clone()),
            false => self.selected.clone(),
        };
        match typed {
            true => self.list_scroll.set_offset(Point::default()),
            false => self.show_lit(cx),
        }
        cx.notify();
    }

    fn step_lit(&mut self, down: bool, cx: &mut Context<Self>) {
        let groups = self.listed(cx);
        let ids: Vec<&String> = groups.iter().flat_map(|g| &g.1).map(|w| &w.id).collect();
        let at = ids.iter().position(|id| Some(*id) == self.lit.as_ref());
        let count = ids.len();
        let to = match (at, down) {
            _ if count == 0 => return,
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        self.lit = Some(ids[to].clone());
        self.show_lit(cx);
        cx.notify();
    }

    fn show_lit(&self, cx: &App) {
        let mut row = 0;
        for (_, its) in self.listed(cx) {
            let at = its.iter().position(|w| Some(&w.id) == self.lit.as_ref());
            if let Some(at) = at {
                // With its title over the first.
                let row = if at == 0 { row } else { row + 1 + at };
                return self.list_scroll.scroll_to_item(row);
            }
            row += its.len() + 1;
        }
    }

    fn pick_listed(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.layout().and_then(|l| l.get(id)).map(|w| w.place);
        match place {
            None => return,
            Some(Place::Anywhere) => {}
            Some(Place::Space) => self.docked = false,
            Some(Place::Docked) => self.docked = true,
        }
        self.selected = Some(id.to_string());
        self.list_open = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// All the windows, to pick one that's closed or under others.
    fn list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let typed = self.search.read(cx).value();
        let group = |(title, its): (&'static str, Vec<&Win>)| {
            let rows: Vec<_> = (its.into_iter())
                .map(|w| {
                    let note = match w.place {
                        _ if w.tabs.len() > 1 => format!("{} tabs", w.tabs.len()),
                        Place::Space => "In Space".into(),
                        Place::Docked => "Docked".into(),
                        Place::Anywhere => String::new(),
                    };
                    let line = div()
                        .flex()
                        .items_center()
                        .gap(size::S8)
                        .h(size::TABLE_ROW)
                        // A button's lines are too low for an underline.
                        .line_height(size::TABLE_ROW)
                        .px(size::S8)
                        .text_size(text::DETAIL)
                        .child(div().flex_1().min_w_0().child(
                            Truncated::new(format!("name-{}", w.id), w.name.clone()).marked(&typed),
                        ))
                        .child(div().text_color(color(t.text_secondary)).child(note));
                    let (view, id) = (cx.entity(), w.id.clone());
                    let picked = self.selected.as_ref() == Some(&w.id);
                    let row = ElementId::from(SharedString::from(format!("window-{}", w.id)));
                    let lit = self.lit.as_ref() == Some(&w.id);
                    let row = Pick::new(row, w.name.clone(), picked, line).lit(lit);
                    let row = row.on_pick(move |window, cx| {
                        view.update(cx, |this, cx| this.pick_listed(&id, window, cx))
                    });
                    row.into_any_element()
                })
                .collect();
            let title = div()
                .px(size::S8)
                .pt(size::S8)
                .pb(size::S4)
                .text_size(text::DETAIL)
                .text_color(color(t.text_secondary))
                .child(title);
            std::iter::once(title.into_any_element()).chain(rows)
        };
        let rows: Vec<_> = self.listed(cx).into_iter().flat_map(group).collect();
        let none = rows.is_empty();
        // The keyboard is in the field, so a screen reader doesn't say by
        // itself which row Enter picks.
        let lit = (self.layout().zip(self.lit.as_ref())).and_then(|(l, id)| l.get(id));
        let says = match none {
            true => NOTHING.to_string(),
            false => lit.map(|w| w.name.clone()).unwrap_or_default(),
        };
        let says = LiveRegion::new("lit-window", says);
        self.popup(window, cx)
            .top(size::CONTROL + size::S4)
            .child(says.absolute().size_0().overflow_hidden())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.on_button != Some("over-list") {
                    this.list_open = false;
                    cx.notify();
                }
            }))
            .child(
                div().p(size::S8).child(
                    TextInput::new(&self.search)
                        .search()
                        .placeholder("Search")
                        .accessibility_label("Search All Windows"),
                ),
            )
            .child(
                div()
                    .id("windows")
                    .max_h(size::CHECK_LIST)
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .pb(size::S8)
                    .children(rows)
                    .when(none, |d| {
                        let none = Note::new(NOTHING, Tone::Secondary);
                        d.child(div().px(size::S8).child(none))
                    }),
            )
    }

    fn toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let view = cx.entity();
        let (place, snap, list) = (view.clone(), view.clone(), view);
        let screen = (self.layout().map(|l| l.screen)).filter(|_| !is_narrow(window));
        let popup = (self.list_open).then(|| deferred(self.list(window, cx)).with_priority(1));
        row()
            .flex_none()
            .gap_x(size::S16)
            .child(
                Radios::new("place", ["In Space", "Docked"])
                    .selected(Some(usize::from(self.docked)))
                    .on_select(move |i, _, cx| {
                        place.update(cx, |this, cx| {
                            this.docked = i == 1;
                            cx.notify();
                        })
                    }),
            )
            .child(
                Checkbox::new("snap")
                    .label("Snap")
                    .checked(self.snap)
                    .on_change(move |on, _, cx| {
                        snap.update(cx, |this, cx| {
                            this.snap = on;
                            cx.notify();
                        })
                    }),
            )
            .child(div().flex_1())
            .children(screen.map(|(w, h)| {
                div()
                    .text_size(text::BODY)
                    .text_color(color(t.text_secondary))
                    .child(format!("{w} × {h}"))
            }))
            .child(
                div()
                    .relative()
                    .child(
                        self.opener("over-list", cx).child(
                            Button::new("all-windows", "All Windows")
                                .icon(icons::caret_down())
                                .selected(self.list_open)
                                .on_click(move |_, window, cx| {
                                    list.update(cx, |this, cx| {
                                        this.list_open = !this.list_open;
                                        if !this.list_open {
                                            return cx.notify();
                                        }
                                        set_text(&this.search, "", window, cx);
                                        this.search.update(cx, |s, cx| s.focus(window, cx));
                                        this.light_found(cx);
                                    })
                                }),
                        ),
                    )
                    .children(popup),
            )
    }

    /// The numbers and the state of the window that's picked.
    fn strip(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        // Always as high: the canvas would change under the pointer else.
        let narrow = is_narrow(window);
        let more = if narrow {
            size::CHECK_ROW + size::S8
        } else {
            Pixels::ZERO
        };
        let strip = column(size::S8)
            .flex_none()
            .h(size::CONTROL + size::CHECK_ROW + size::S8 * 3. + size::LINE * 2. + more)
            .overflow_hidden()
            .px(size::S12)
            .py(size::S8)
            .bg(color(t.surface_raised))
            .border(size::LINE)
            .border_color(color(t.divider));
        let Some(w) = self.picked() else {
            let say = "Drag a window to move it, and its edges to resize it. Alt: no snapping.";
            return strip.child(Note::new(say, Tone::Secondary));
        };
        let numbers = FIELDS.iter().zip(&self.fields).enumerate();
        let numbers: Vec<_> = numbers
            .map(|(i, (label, field))| {
                let view = cx.entity();
                let number = TextInput::new(field).accessibility_label(*label).number(
                    move |action, window, cx| {
                        let by = match action {
                            StepAction::Increment => 1,
                            StepAction::Decrement => -1,
                        };
                        view.update(cx, |this, cx| {
                            this.nudge(i, by, cx);
                            // It isn't written while it's typed in.
                            if let Some(r) = this.picked().map(|w| w.rect) {
                                let n = [r.x, r.y, r.w, r.h][i].to_string();
                                set_text(&this.fields[i], &n, window, cx);
                            }
                        });
                    },
                );
                div()
                    .flex()
                    .items_center()
                    .gap(size::S4)
                    .text_size(text::DETAIL)
                    .text_color(color(t.text_secondary))
                    .when(narrow, |d| d.flex_1())
                    // Only its first letter, for four digits to fit.
                    .child(if narrow { &label[..1] } else { *label })
                    .child(match narrow {
                        true => div().flex_1().min_w_0().child(number),
                        false => div().w(size::NUMBER_FIELD - size::S16).child(number),
                    })
            })
            .collect();
        type Set = fn(&mut Win, bool);
        let flags: [(&'static str, bool, Set); 4] = [
            ("Open", w.open, |w, on| w.open = on),
            ("Minimized", w.minimized, |w, on| w.minimized = on),
            ("Locked", w.locked, |w, on| w.locked = on),
            ("Compact", w.compact, |w, on| w.compact = on),
        ];
        let flags = flags.map(|(label, on, set)| {
            let view = cx.entity();
            Checkbox::new(label)
                .label(label)
                .checked(on)
                // A stack is open while one of its tabs is.
                .disabled(label == "Open" && w.is_stack())
                .on_change(move |on, _, cx| view.update(cx, |this, cx| this.set_flag(set, on, cx)))
        });
        let line = || div().flex().items_center().gap(size::S16);
        let name = div()
            .flex_1()
            .min_w_0()
            .text_size(text::HEADER)
            .text_color(color(t.text_strong))
            .child(Truncated::new("picked", self.names_here(w).join(", ")));
        let name = line().h(size::CHECK_ROW).child(name);
        match narrow {
            true => strip
                .child(name)
                .child(line().h(size::CHECK_ROW).children(flags))
                .child(line().gap(size::S8).children(numbers)),
            false => strip
                .child(name.children(flags))
                .child(line().children(numbers)),
        }
    }

    fn foot(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = self.draft.as_ref();
        let others = draft.map_or(&[][..], |d| &d.others);
        let changed = draft.is_some_and(Draft::is_changed);
        let failed = draft.is_none_or(|d| d.problem.is_some());
        let steps = draft.is_some_and(|d| !d.steps.is_empty());
        let can_write = self.files.read(cx).can_write();
        let characters = self.files.read(cx).owners(Who::Character);
        let says = draft.and_then(|d| layout_draft::says(&[d], characters));
        let also = match others.len() {
            0 => "Also Save To".to_string(),
            n => format!("Also Save To ({n})"),
        };
        let view = cx.entity();
        let (undo, open, discard, save) = (view.clone(), view.clone(), view.clone(), view.clone());
        let popup = self.others_open.then(|| {
            let files = self.files.clone();
            // It's saved for the one picked anyway.
            let own = files.read(cx).picked(Who::Character).map(|o| o.id);
            let ticked: Vec<u64> = others.iter().copied().chain(own).collect();
            let list = picker::picker(
                "others",
                Who::Character,
                &files,
                &ticked,
                true,
                move |id, _, cx| {
                    view.update(cx, |this, cx| {
                        if own == Some(id) {
                            return;
                        }
                        let Some(draft) = &mut this.draft else { return };
                        match draft.others.iter().position(|o| *o == id) {
                            Some(at) => drop(draft.others.remove(at)),
                            None => draft.others.push(id),
                        }
                        cx.notify();
                    })
                },
                &self.shared,
                window,
                cx,
            );
            let list = self
                .popup(window, cx)
                .bottom(size::CONTROL + size::S4)
                .h(size::CHECK_LIST)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.on_button != Some("over-others") {
                        this.others_open = false;
                        cx.notify();
                    }
                }))
                .child(list);
            deferred(list).with_priority(1)
        });
        let undo = steps.then(|| {
            Button::new("undo-change", "Undo")
                .on_click(move |_, _, cx| undo.update(cx, |this, cx| this.step_back(cx)))
                .into_any_element()
        });
        let also = Button::new("also", also)
            .selected(self.others_open)
            .on_click(move |_, _, cx| {
                open.update(cx, |this, cx| {
                    this.others_open = !this.others_open;
                    cx.notify();
                })
            });
        let also = self
            .opener("over-others", cx)
            .child(also)
            .tip("The next sync from your main replaces the layout of the others.");
        let also = div().relative().child(also).children(popup);
        // Its height is the same whatever it says, for the canvas.
        let row = SaveRow {
            changes: says,
            can_discard: changed,
            can_save: changed && !failed && can_write,
            beside: undo,
            before: Some(also.into_any_element()),
            narrow: is_narrow(window),
            ..SaveRow::default()
        };
        row.draw(
            move |cx| discard.update(cx, |this, cx| this.cancel(cx)),
            move |cx| save.update(cx, |this, cx| this.save(cx)),
        )
    }
}

/// Whether the page beside the characters is a narrow one.
fn is_narrow(window: &Window) -> bool {
    window.viewport_size().width - size::PICKER - size::S16 * 2. < size::LAYOUT_NARROW
}

impl Render for WindowLayout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let failed = self.draft.as_ref().and_then(|d| d.problem.clone());
        let body = match failed {
            Some(e) => {
                let say = format!("Its windows can't be shown: {e}.");
                div().flex_1().child(Note::new(say, Tone::Negative))
            }
            None => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(size::S12)
                .child(self.canvas(window, cx))
                .child(self.strip(window, cx)),
        };
        div()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // The first Escape empties the search.
                let typed = this.list_open && !this.search.read(cx).value().is_empty();
                let open = this.list_open || this.others_open;
                if ev.keystroke.key == "escape" && open && !typed {
                    (this.list_open, this.others_open) = (false, false);
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
                let searching = this.list_open && {
                    let field = this.search.read(cx).focus_handle(cx);
                    field.is_focused(window) && !ev.keystroke.modifiers.modified()
                };
                if let (true, key @ ("down" | "up")) = (searching, ev.keystroke.key.as_str()) {
                    this.step_lit(key == "down", cx);
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .gap(size::S12)
            .px(size::S16)
            .pt(size::S12)
            .pb(size::S8)
            .child(self.toolbar(window, cx))
            .child(body)
            .child(self.foot(window, cx))
            // Under Save, which it isn't part of.
            .child(
                div()
                    .flex_none()
                    .pt(size::S12)
                    .child(self.ship_names.clone()),
            )
    }
}
