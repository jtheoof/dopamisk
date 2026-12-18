//! Table (docs/design.md, List and table): 24 px rows, column headers in
//! `text-secondary` with a small sort caret, `hover` on the row under the
//! pointer, numbers right aligned. Only the rows in sight are drawn, so a
//! table of thousands is as quick as one of ten. Columns wider than the
//! window scroll sideways, the header with them.
//!
//! The view keeps a [`TableScroll`] and gives the columns, how many rows
//! there are and how to draw a cell. Sorting is the view's: a click on a
//! header only says which column was picked. [`fit_column`] works out a
//! column's width from its text.
//!
//! From the keyboard: the headers are buttons, and the rows take the
//! focus to scroll with the arrows, Page Up and Down, Home and End.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, uniform_list, AnyElement, App, ClickEvent, ElementId, IntoElement,
    KeyDownEvent, Pixels, RenderOnce, ScrollHandle, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window,
};
use gpui_base::{Scrollbar, ScrollbarMode};

use super::frame::{self, Cut, KeyPress};
use super::{icons, Tip as _};
use crate::panel::theme::{color, size, text, tokens};

/// A column of a [`Table`].
#[derive(Clone)]
pub struct TableColumn {
    title: SharedString,
    tip: Option<SharedString>,
    width: Pixels,
    right: bool,
    grow: bool,
    sortable: bool,
}

impl TableColumn {
    /// `title` in Title Case; `width` from [`fit_column`] or `theme::size`.
    pub fn new(title: impl Into<SharedString>, width: Pixels) -> Self {
        TableColumn {
            title: title.into(),
            tip: None,
            width,
            right: false,
            grow: false,
            sortable: true,
        }
    }

    /// What the column says, in a tooltip on its header.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into());
        self
    }

    /// Aligned right: numbers.
    pub fn right(mut self) -> Self {
        self.right = true;
        self
    }

    /// Takes the width the window has left.
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    /// Its header does nothing.
    pub fn unsortable(mut self) -> Self {
        self.sortable = false;
        self
    }
}

/// How far a table is scrolled: kept by the view, for as long as the rows
/// are the same things.
#[derive(Clone, Default)]
pub struct TableScroll {
    rows: UniformListScrollHandle,
    columns: ScrollHandle,
}

impl TableScroll {
    /// Back to the first row.
    pub fn to_top(&self) {
        self.rows.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn to_row(&self, row: usize) {
        self.rows.scroll_to_item(row, ScrollStrategy::Center);
    }
}

/// The width a column needs for its title and `texts`, within
/// `theme::size`'s limits. Work it out when the rows change, not at every
/// frame.
pub fn fit_column<'a>(
    title: &'a str,
    texts: impl Iterator<Item = &'a str>,
    window: &Window,
    cx: &App,
) -> Pixels {
    let mut style = window.text_style();
    style.font_family = crate::panel::theme::font(cx);
    let measure = |text: &str| {
        let text = SharedString::from(text.to_string());
        let run = style.to_run(text.len());
        window
            .text_system()
            .shape_line(text, text::DETAIL, &[run], None)
            .width
    };
    // Laying out each text would be slow with thousands: the widest going
    // by its letters is as good.
    let mut letters: HashMap<char, Pixels> = HashMap::new();
    let mut widest = ("", Pixels::ZERO);
    for text in texts {
        let width = text.chars().fold(Pixels::ZERO, |sum, c| {
            let letter = letters
                .entry(c)
                .or_insert_with(|| measure(c.encode_utf8(&mut [0; 4])));
            sum + *letter
        });
        if width > widest.1 {
            widest = (text, width);
        }
    }
    let title = measure(title) + size::ICON_SMALL + size::S4;
    let widest = title.max(measure(widest.0)).max(widest.1);
    // A pixel more, as the width is rounded where it's drawn.
    (widest.ceil() + size::LINE + size::S8 * 2.).clamp(size::COLUMN_MIN, size::COLUMN_MAX)
}

type Cell = Rc<dyn Fn(usize, usize, &mut Window, &mut App) -> AnyElement>;
type OnSort = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnRow = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Table {
    id: SharedString,
    columns: Rc<Vec<TableColumn>>,
    rows: usize,
    cell: Cell,
    scroll: TableScroll,
    sorted: Option<(usize, bool)>,
    on_sort: Option<OnSort>,
    on_click: Option<OnRow>,
}

impl Table {
    /// `cell` draws the content of a cell, by row and column: text takes
    /// the table's size and colour, and is cut off with "…".
    pub fn new(
        id: impl Into<SharedString>,
        columns: Vec<TableColumn>,
        rows: usize,
        scroll: &TableScroll,
        cell: impl Fn(usize, usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Table {
            id: id.into(),
            columns: Rc::new(columns),
            rows,
            cell: Rc::new(cell),
            scroll: scroll.clone(),
            sorted: None,
            on_sort: None,
            on_click: None,
        }
    }

    /// The column the rows are sorted by, and whether largest first.
    pub fn sorted(mut self, by: Option<(usize, bool)>) -> Self {
        self.sorted = by;
        self
    }

    /// A header was pressed.
    pub fn on_sort(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_sort = Some(Rc::new(f));
        self
    }

    /// A row was clicked.
    pub fn on_click(
        mut self,
        f: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    fn header(&self, index: usize, window: &mut Window, cx: &mut App) -> AnyElement {
        let t = tokens(window, cx);
        let column = &self.columns[index];
        let sorted = self.sorted.filter(|(i, _)| *i == index).map(|(_, d)| d);
        let caret = sorted.map(|largest_first| {
            if largest_first {
                icons::caret_down()
            } else {
                icons::caret_up()
            }
            .size(size::ICON_SMALL)
            .flex_none()
        });
        let title = div().min_w_0().truncate().child(column.title.clone());
        let content = |d: gpui::Div| {
            if column.right {
                d.justify_end().children(caret).child(title)
            } else {
                d.child(title).children(caret)
            }
        };
        let inside = content(
            div()
                .flex()
                .items_center()
                .gap(size::S4)
                .size_full()
                .px(size::S8),
        );
        let id: ElementId =
            ElementId::NamedInteger(format!("{}-header", self.id).into(), index as u64);
        let Some(on_sort) = self.on_sort.clone().filter(|_| column.sortable) else {
            return cell_box(column)
                .id(id)
                .when_some(column.tip.clone(), |d, tip| d.tip(tip))
                .child(inside)
                .into_any_element();
        };
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&id, &focus, window, cx);
        let ring = frame::shows_ring(&focus, window);
        let spoken = match sorted {
            Some(true) => format!("{}, Sorted Largest First", column.title),
            Some(false) => format!("{}, Sorted Smallest First", column.title),
            None => format!("Sort by {}", column.title),
        };
        let button = gpui_base::Button::new(id)
            .track_focus(&focus)
            .accessibility_label(spoken)
            .size_full()
            .cursor_pointer()
            .text_color(color(if sorted.is_some() {
                t.text
            } else {
                t.text_secondary
            }))
            .hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
            .active(|s| s.bg(color(t.pressed)))
            .map(|b| keys.listen(b))
            .when(keys.down, |b| b.bg(color(t.pressed)))
            .when_some(column.tip.clone(), |b, tip| b.tip(tip))
            .on_click(move |_, window, cx| on_sort(index, window, cx))
            .child(inside);
        cell_box(column)
            .relative()
            .child(button)
            .when(ring, |d| {
                // Inside: the header is against the table's edge.
                d.child(ring_inside(color(t.border_primary)))
            })
            .into_any_element()
    }
}

/// A focus ring along an element's own edge.
fn ring_inside(border: gpui::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| frame::paint(bounds, Cut::None, None, border, window),
    )
    .absolute()
    .inset_0()
}

fn cell_box(column: &TableColumn) -> gpui::Div {
    div()
        .flex_none()
        .w(column.width)
        .when(column.grow, |d| d.flex_grow(1.))
        .h_full()
}

impl RenderOnce for Table {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let id = |part: &str| SharedString::from(format!("{}-{part}", self.id));
        let headers: Vec<AnyElement> = (0..self.columns.len())
            .map(|i| self.header(i, window, cx))
            .collect();
        let width = self
            .columns
            .iter()
            // The bar down the side lies over the end of the rows.
            .fold(size::SCROLLBAR, |sum, c| sum + c.width);

        let (columns, cell, on_click) = (
            self.columns.clone(),
            self.cell.clone(),
            self.on_click.clone(),
        );
        let row_id = id("row");
        let hover = color(t.hover);
        let list = uniform_list(id("rows"), self.rows, move |range, window, cx| {
            range
                .map(|row| {
                    let cells = columns.iter().enumerate().map(|(i, column)| {
                        cell_box(column)
                            .flex()
                            .items_center()
                            .when(column.right, |d| d.justify_end())
                            .px(size::S8)
                            .child(div().min_w_0().truncate().child(cell(row, i, window, cx)))
                    });
                    let cells: Vec<_> = cells.collect();
                    div()
                        .id(ElementId::NamedInteger(row_id.clone(), row as u64))
                        .flex()
                        .w_full()
                        .h(size::TABLE_ROW)
                        .pr(size::SCROLLBAR)
                        .hover(|s| s.bg(hover))
                        .when_some(on_click.clone(), |d, f| {
                            d.cursor_pointer()
                                .on_click(move |ev, window, cx| f(row, ev, window, cx))
                        })
                        .children(cells)
                })
                .collect()
        })
        .track_scroll(&self.scroll.rows)
        .size_full();

        let focus = window
            .use_keyed_state(id("focus"), cx, |_, cx| cx.focus_handle().tab_stop(true))
            .read(cx)
            .clone();
        let ring = frame::shows_ring(&focus, window);
        let (rows, scroll) = (self.rows, self.scroll.rows.clone());
        let keys = move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            if ev.keystroke.modifiers.modified() || rows == 0 {
                return;
            }
            let (top, page) = {
                let handle = &scroll.0.borrow().base_handle;
                let rows = |height: Pixels| (height / size::TABLE_ROW).floor().max(0.) as usize;
                (rows(-handle.offset().y), rows(handle.bounds().size.height))
            };
            let page = page.max(1);
            let to = match ev.keystroke.key.as_str() {
                "down" => top + 1,
                "up" => top.saturating_sub(1),
                "pagedown" => top + page,
                "pageup" => top.saturating_sub(page),
                "home" => 0,
                "end" => rows - 1,
                _ => return,
            };
            scroll.scroll_to_item_strict(to.min(rows - 1), ScrollStrategy::Top);
            cx.stop_propagation();
            window.refresh();
        };
        // The bar along the bottom has its own place, under the rows.
        let wider = self.scroll.columns.max_offset().x > Pixels::ZERO;
        let bar = |axis: Scrollbar| axis.mode(ScrollbarMode::Always).viewport_from_layout();

        div()
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .text_size(text::DETAIL)
            .child(
                div()
                    .id(id("sideways"))
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.scroll.columns)
                    .restrict_scroll_to_axis()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h_full()
                            .min_w_full()
                            .w(width)
                            .when(wider, |d| d.pb(size::SCROLLBAR))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .h(size::TABLE_ROW)
                                    .pr(size::SCROLLBAR)
                                    .border_b_1()
                                    .border_color(color(t.divider))
                                    .text_color(color(t.text_secondary))
                                    .children(headers),
                            )
                            .child(
                                div()
                                    .id(id("body"))
                                    .track_focus(&focus)
                                    .on_key_down(keys)
                                    .flex_1()
                                    .min_h_0()
                                    .child(list),
                            ),
                    ),
            )
            // Over the rows, at the window's edge however far the columns
            // are scrolled.
            .child(
                div()
                    .absolute()
                    .top(size::TABLE_ROW)
                    .bottom(if wider { size::SCROLLBAR } else { Pixels::ZERO })
                    .right_0()
                    .w(size::SCROLLBAR)
                    .child(bar(Scrollbar::vertical(&self.scroll.rows).id(id("down")))),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(size::SCROLLBAR)
                    .child(bar(
                        Scrollbar::horizontal(&self.scroll.columns).id(id("across"))
                    )),
            )
            .when(ring, |d| d.child(ring_inside(color(t.border_primary))))
    }
}
