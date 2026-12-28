//! The scanner's options, shown in place of the scan: when it opens, whom
//! it leaves out, and the columns of the pilots' table.

use gpui::{div, prelude::*, App, Context, Entity, IntoElement, SharedString, Window};
use gpui_component::scroll::ScrollableElement as _;

use super::view::ScannerView;
use super::Scanner;
use crate::panel::kit::{
    column, icons, row, Button, ButtonRow, Checkbox, FormRow, Section, TextInput, Tip as _,
};
use crate::panel::theme::size;
use crate::scanner::pilots::Column;

impl ScannerView {
    pub(super) fn options(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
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
        let left_out = Section::new("Left Out")
            .subtitle("Pilots, corporations and alliances to hide from scans.")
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
                    .child(div().flex_1().min_w_0().child(
                        TextInput::new(&self.name).placeholder("Pilot, corporation or alliance"),
                    ))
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
            });

        let hidden = Column::ALL.into_iter().filter(|c| !shown.contains(c));
        let all: Vec<Column> = shown.iter().copied().chain(hidden).collect();
        let count = shown.len();
        let columns = Section::new("Columns")
            .subtitle("Those ticked show in the table of pilots, in this order.")
            .children(
                all.into_iter()
                    .enumerate()
                    .map(|(i, c)| self.column_row(i, c, count, narrow).into_any_element()),
            );

        div()
            .size_full()
            .child(
                column(size::SECTION_GAP)
                    .p(size::S16)
                    .child(opening)
                    .child(left_out)
                    .child(columns),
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
    ) -> impl IntoElement {
        let on = index < shown;
        let step = |to: usize| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                state.update(cx, |s, cx| s.move_column(index, to, cx))
            }
        };
        let title = column.title();
        let id = |part: &str| SharedString::from(format!("column-{part}-{}", column.key()));
        div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::FORM_ROW)
            .child(
                div()
                    .id(id("label"))
                    .map(|d| {
                        if narrow {
                            // No room for the help next to it.
                            d.flex_1().min_w_0().tip(column.help())
                        } else {
                            d.flex_none().w(size::LABEL_COLUMN)
                        }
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
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.secondary_line(id("help"), column.help())),
                )
            })
            .when(on, |d| {
                d.child(
                    ButtonRow::new()
                        .button(
                            Button::icon_only(id("up"), icons::MOVE_UP, format!("Move {title} Up"))
                                .disabled(index == 0)
                                .on_click(step(index.saturating_sub(1))),
                        )
                        .button(
                            Button::icon_only(
                                id("down"),
                                icons::MOVE_DOWN,
                                format!("Move {title} Down"),
                            )
                            .disabled(index + 1 == shown)
                            .on_click(step(index + 1)),
                        ),
                )
            })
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
