//! The scanner's options, shown in place of the scan: when it opens, whom
//! it leaves out, and the columns of the pilots' table.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FocusHandle, IntoElement, KeyDownEvent,
    Role, SharedString, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::view::{ScannerView, LINE};
use super::Scanner;
use crate::panel::kit::{
    self, column, icons, row, Button, ButtonRow, Checkbox, FormRow, Section, TextInput, Tip as _,
};
use crate::panel::screens::characters::DragGhost;
use crate::panel::theme::{color, size, tokens};
use crate::panel::tokens::Tokens;
use crate::scanner::pilots::Column;
use crate::scanner::thousands;

fn pilots(n: usize) -> String {
    match n {
        1 => "1 pilot".to_string(),
        n => format!("{} pilots", thousands(n as u64)),
    }
}

/// A column that's dragged to another place.
struct Dragged(Column);

impl ScannerView {
    pub(super) fn options(
        &self,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = self.state.read(cx);
        let settings = state.settings(cx).clone();
        let shown = state.columns(cx);

        let opening = Section::new("When You Copy in the Game")
            .subtitle(
                "A copied scan opens here by itself. Probe Scanner results don't open, but \
                 their wormholes go on the map.",
            )
            .help(
                "In the game, click in Local's member list or the directional scanner's \
                 results, then press Ctrl+A and Ctrl+C. Pilots' names are sent to EVE's \
                 public API, and their IDs to zKillboard. A d-scan is sent nowhere, \
                 unless you generate a link to it.",
            )
            .child(
                Checkbox::new("watch-pilots")
                    .label("Open for a List of Pilots")
                    .checked(settings.watch_pilots)
                    .on_change(self.change(|s, on, cx| s.set_watch(true, on, cx))),
            )
            .child(
                Checkbox::new("watch-dscans")
                    .label("Open for a D-Scan")
                    .checked(settings.watch_dscans)
                    .on_change(self.change(|s, on, cx| s.set_watch(false, on, cx))),
            );

        let names = settings.left_out.iter().map(|name| {
            let (state, gone) = (self.state.clone(), name.clone());
            Button::new(SharedString::from(format!("left-out-{name}")), name.clone())
                .icon(icons::REMOVE)
                .accessibility_label(format!("Remove {name}"))
                .on_click(move |_, _, cx| {
                    state.update(cx, |s, cx| s.remove_left_out(gone.clone(), cx))
                })
        });
        let fleet = match state.fleet.names().len() {
            0 if state.fleet.is_unreadable() => "Can't be read".to_string(),
            0 => "Nobody".to_string(),
            n => pilots(n),
        };
        let to_add = state.not_in_fleet();
        let left_out = Section::new("Left Out")
            .subtitle("Hidden from scans of pilots.")
            .child(
                Checkbox::new("leave-out-own")
                    .label("Leave Out Own Characters")
                    .checked(settings.leave_out_own)
                    .on_change(self.change(|s, on, cx| s.set_leave_out_own(on, cx))),
            )
            .child(
                Checkbox::new("leave-out-friends")
                    .label("Leave Out Friendly Pilots")
                    .checked(settings.leave_out_friends)
                    .on_change(self.change(|s, on, cx| s.set_leave_out_friends(on, cx))),
            )
            .child(
                FormRow::new("Also Leave Out")
                    .map(|row| if narrow { row.stacked() } else { row })
                    .child(
                        div().flex_1().min_w_0().child(
                            TextInput::new(&self.name)
                                .placeholder("Pilot, corporation, alliance or militia"),
                        ),
                    )
                    .child(
                        Button::new("leave-out", "Add Name")
                            .disabled(self.name.read(cx).value().trim().is_empty())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.leave_out(window, cx)),
                            ),
                    ),
            )
            .when(!settings.left_out.is_empty(), |s| {
                s.child(row().py(size::S4).children(names))
            })
            .child(
                FormRow::new("Fleet")
                    .child(div().flex_1().min_w_0().child(fleet))
                    .child(
                        ButtonRow::new()
                            .button(
                                Button::new("add-fleet", "Add This Scan")
                                    .accessibility_label("Add This Scan to Fleet")
                                    .disabled(to_add.is_none_or(|n| n == 0))
                                    .tip(match to_add {
                                        Some(0) => "All of them are in the fleet".into(),
                                        Some(n) => format!("Adds {}", pilots(n)),
                                        None => "No pilots are scanned".into(),
                                    })
                                    .on_click(self.on(Scanner::add_fleet)),
                            )
                            .button(
                                Button::new("clear-fleet", "Clear")
                                    .accessibility_label("Clear Fleet")
                                    .disabled(state.fleet.is_clear())
                                    .on_click(self.on(Scanner::clear_fleet)),
                            ),
                    ),
            );

        let count = shown.len();
        let hidden = Column::ALL.into_iter().filter(|c| !shown.contains(c));
        let hidden: Vec<Column> = hidden.collect();
        let row_of = |(i, c)| self.column_row(i, c, count, narrow, window, cx);
        let ticked = shown.iter().copied().enumerate().map(row_of);
        let others = hidden.iter().map(|c| row_of((count, *c)));
        let line = div()
            .h(size::LINE)
            .my(size::S4)
            .bg(color(tokens(window, cx).divider));
        let columns = Section::new("Columns")
            .subtitle("Those ticked show in the table of pilots, in this order.")
            .action(
                Button::new("reset-columns", "Reset Columns")
                    .icon(icons::RESET)
                    .disabled(settings.columns.is_empty())
                    .on_click(self.on(Scanner::reset_columns)),
            )
            .children(ticked)
            .when(!hidden.is_empty(), |s| s.child(line).children(others));

        div()
            .size_full()
            .child(
                kit::columns([
                    column(size::SECTION_GAP).child(opening).child(left_out),
                    column(size::SECTION_GAP).child(columns),
                ])
                .p(size::S16),
            )
            .overflow_y_scrollbar()
    }

    /// The `index`th column of the table, or after the `shown` ones, one
    /// that isn't in it.
    fn column_row(
        &self,
        index: usize,
        column: Column,
        shown: usize,
        narrow: bool,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let on = index < shown;
        let title = column.title();
        let id = |part: &str| SharedString::from(format!("column-{part}-{}", column.key()));
        let step = |to: Option<usize>, icon, says: &str| {
            let state = self.state.clone();
            div().flex().flex_none().size(size::TAB_CLOSE).children(
                to.filter(|to| *to < shown).map(|to| {
                    // The keyboard has the grip for it.
                    div()
                        .id(id(says))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size_full()
                        .text_color(color(t.text))
                        .invisible()
                        .group_hover(LINE, |s| s.visible())
                        .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
                        .active(|s| s.bg(color(t.pressed)))
                        .role(Role::Button)
                        .aria_label(format!("Move {title} {says}"))
                        .tip(format!("Move {says}"))
                        .on_click(move |_, _, cx| {
                            state.update(cx, |s, cx| s.move_column(index, to, cx))
                        })
                        .child(Icon::new(icon).size(size::ICON))
                }),
            )
        };
        let grip = div().flex_none().w(size::GRIP).children(
            self.grips
                .get(&column)
                .filter(|_| on)
                .map(|focus| self.grip(index, column, focus, t)),
        );
        let state = self.state.clone();
        div()
            .id(id("row"))
            .group(LINE)
            .flex()
            .items_center()
            .gap(size::S8)
            .h(size::CHECK_ROW)
            .pr(size::S8)
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|s| s.bg(color(t.hover)))
            .child(grip)
            .child(
                div()
                    .id(id("label"))
                    .map(|d| match narrow {
                        // No room for the help next to it.
                        true => d.flex_1().min_w_0().tip(column.help()),
                        false => d.flex_none().w(size::LABEL_COLUMN),
                    })
                    .child(
                        Checkbox::new(id("shown"))
                            .label(title)
                            .checked(on)
                            .disabled(column == Column::Pilot)
                            .on_change(self.change(move |s, on, cx| s.show_column(column, on, cx))),
                    ),
            )
            .when(!narrow, |d| {
                let help = self.secondary_line(id("help"), column.help());
                d.child(div().flex_1().min_w_0().child(help))
            })
            .when(on, |d| {
                let (over, edge) = (color(t.selected), color(t.border_primary));
                d.child(step(index.checked_sub(1), icons::MOVE_UP, "Up"))
                    .child(step(Some(index + 1), icons::MOVE_DOWN, "Down"))
                    .drag_over::<Dragged>(move |s, d, _, _| match d.0 == column {
                        true => s,
                        false => s.bg(over).border_color(edge),
                    })
                    .on_drop(move |d: &Dragged, _, cx| {
                        let what = d.0;
                        state.update(cx, |s, cx| {
                            let columns = s.columns(cx);
                            if let Some(from) = columns.iter().position(|c| *c == what) {
                                s.move_column(from, index, cx);
                            }
                        })
                    })
            })
            .into_any_element()
    }

    /// What a column is dragged by, or moved with the arrow keys.
    fn grip(&self, index: usize, column: Column, focus: &FocusHandle, t: Tokens) -> AnyElement {
        let title = column.title();
        let state = self.state.clone();
        div()
            .id(SharedString::from(format!("column-grip-{}", column.key())))
            .track_focus(focus)
            .flex()
            .items_center()
            .justify_center()
            .w(size::GRIP)
            .h(size::TABLE_ROW)
            .cursor_grab()
            .role(Role::Button)
            .aria_label(format!("Move {title}"))
            .border_1()
            .border_color(gpui::transparent_black())
            .text_color(color(t.text_secondary))
            .group_hover(LINE, |s| s.text_color(color(t.text)))
            .focus_visible(|s| {
                s.border_color(color(t.border_primary))
                    .text_color(color(t.text_strong))
            })
            .tip("Drag it, or press Up or Down.")
            .child(Icon::new(icons::GRIP).size(size::ICON))
            .on_drag(Dragged(column), move |_, _, _, cx| {
                cx.new(|_| DragGhost(title.into()))
            })
            .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                let to = match ev.keystroke.key.as_str() {
                    "down" => Some(index + 1),
                    "up" => index.checked_sub(1),
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(to) = to {
                    state.update(cx, |s, cx| s.move_column(index, to, cx));
                }
            })
            .into_any_element()
    }

    /// Leave out the name typed.
    pub(super) fn leave_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        crate::panel::kit::set_text(&self.name, "", window, cx);
        self.state.update(cx, |s, cx| s.add_left_out(name, cx));
    }

    /// A checkbox's handler calling `f` on the state.
    fn change(
        &self,
        f: impl Fn(&mut Scanner, bool, &mut Context<Scanner>) + 'static,
    ) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let state: Entity<Scanner> = self.state.clone();
        move |on, _, cx| state.update(cx, |s, cx| f(s, on, cx))
    }
}
