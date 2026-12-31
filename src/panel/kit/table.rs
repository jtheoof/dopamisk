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
//! A click selects a row, a double-click opens it, where the view has
//! something to open, or one click does ([`Table::opens_at_once`]). From the keyboard, the headers are buttons, and the
//! rows take the focus: the arrows, Page Up and Down, Home and End move
//! the selection, or scroll where there's none, and Enter opens. After them
//! come the links in the selected row, one of each column: the arrows go on
//! to the next row's.

use std::cell::Cell as Shared;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, uniform_list, AnyElement, App, ClickEvent, ElementId, FocusHandle,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, RenderOnce, Role,
    ScrollHandle, ScrollStrategy, SharedString, UniformListScrollHandle, Window,
};
use gpui_base::{Scrollbar, ScrollbarMode};

use super::frame::{self, Cut, KeyPress};
use super::layout::{tip_of_chosen, where_drawn, DrawnAt, Legend};
use super::share::row_bar;
use super::{icons, NameLink, Tip as _, Truncated};
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::Tokens;

/// A column of a [`Table`].
#[derive(Clone)]
pub struct TableColumn {
    title: SharedString,
    tip: Option<Legend>,
    width: Pixels,
    right: bool,
    grow: bool,
    sortable: bool,
    untitled: bool,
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
            untitled: false,
        }
    }

    /// What the column says, in a tooltip on its header.
    pub fn tip(mut self, tip: impl Into<SharedString>) -> Self {
        self.tip = Some(tip.into().into());
        self
    }

    /// The same, with what the colours in it mean.
    pub fn legend(mut self, tip: Legend) -> Self {
        self.tip = Some(tip);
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

    /// Its title is only in its tooltip and for screen readers, where the
    /// column is no wider than an icon.
    pub fn untitled(mut self) -> Self {
        self.untitled = true;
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
    /// The row that's lit up from the keyboard, or as selected.
    lit: Rc<Shared<Option<usize>>>,
}

impl TableScroll {
    /// Back to the first row.
    pub fn to_top(&self) {
        self.rows.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn to_row(&self, row: usize) {
        self.rows.scroll_to_item(row, ScrollStrategy::Center);
    }

    /// Whether a cell is drawn in a row that's lit up, where dim and coloured
    /// text is too faint.
    pub fn is_lit(&self, row: usize) -> bool {
        self.lit.get() == Some(row)
    }
}

/// A scrollbar that doesn't fade: nothing else says there's more.
pub fn always_there(id: &'static str, scroll: &ScrollHandle) -> impl IntoElement {
    gpui_base::Scrollbar::vertical(scroll)
        .id(id)
        .mode(gpui_base::ScrollbarMode::Always)
}

/// A page that a table is in as high as all of its rows are: only the page
/// scrolls, and the header stays in sight for as long as rows are.
#[derive(Clone)]
pub struct Page {
    pub scroll: ScrollHandle,
    /// How far down in the page the table begins.
    pub top: Pixels,
}

impl Page {
    /// How much of a table so high is over the page's top edge.
    fn past(&self, most: Pixels) -> Pixels {
        (-self.scroll.offset().y - self.top).clamp(Pixels::ZERO, most.max(Pixels::ZERO))
    }

    /// Scroll no further than it takes to see what's from `top` to `bottom`
    /// in the table, under its header.
    fn show(&self, top: Pixels, bottom: Pixels) {
        let mut offset = self.scroll.offset();
        let high = self.scroll.bounds().size.height;
        let (first, last) = (self.top + top - size::TABLE_ROW, self.top + bottom);
        offset.y = offset.y.min(high - last).max(-first).min(Pixels::ZERO);
        self.scroll.set_offset(offset);
    }
}

/// The width a column needs for its title and `texts`, within
/// `theme::size`'s limits. Work it out when the rows change, not at every
/// frame.
pub fn fit_column(
    title: &str,
    texts: impl Iterator<Item = SharedString>,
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
    let mut widest = (SharedString::default(), Pixels::ZERO);
    for text in texts {
        if widest.1 >= size::COLUMN_MAX {
            return size::COLUMN_MAX;
        }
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
    let widest = title.max(measure(&widest.0)).max(widest.1);
    // A pixel more, as the width is rounded where it's drawn.
    (widest.ceil() + size::LINE + size::S8 * 2.).clamp(size::COLUMN_MIN, size::COLUMN_MAX)
}

/// What a cell of a [`Table`] shows.
pub enum TableCell {
    /// Cut off with "…" where it doesn't fit, and then all of it in a
    /// tooltip.
    Text(SharedString),
    /// The same, less strong.
    Secondary(SharedString),
    /// A name with a web page of its own.
    Link {
        text: SharedString,
        tip: SharedString,
        url: SharedString,
    },
    Empty,
    Element(AnyElement),
}

/// The group of a row, for what changes when it's under the pointer.
pub const ROW: &str = "table-row";

type Cell = Rc<dyn Fn(usize, usize, &mut Window, &mut App) -> TableCell>;
/// How long the two parts of a row's bar are.
type Bar = Rc<dyn Fn(usize, &App) -> [f32; 2]>;
type Whole = Rc<dyn Fn(usize, &mut Window, &mut App) -> Option<AnyElement>>;
type About = Rc<dyn Fn(usize, Tokens, &App) -> Option<Legend>>;
type Labels = Rc<dyn Fn(usize, &App) -> Option<SharedString>>;
type OnSort = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnRow = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnMenu = Rc<dyn Fn(usize, Point<Pixels>, Option<Pixels>, &mut Window, &mut App)>;
type OnHover = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Table {
    id: SharedString,
    columns: Rc<Vec<TableColumn>>,
    rows: usize,
    cell: Cell,
    scroll: TableScroll,
    sorted: Option<(usize, bool)>,
    selected: Option<usize>,
    on_sort: Option<OnSort>,
    on_select: Option<OnRow>,
    on_open: Option<OnRow>,
    on_menu: Option<OnMenu>,
    on_remove: Option<OnRow>,
    on_hover: Option<OnHover>,
    at_once: bool,
    labels: Option<Labels>,
    headless: bool,
    row: Pixels,
    bar: Option<Bar>,
    about: Option<About>,
    whole: Option<Whole>,
    corner: Option<AnyElement>,
    page: Option<Page>,
}

impl Table {
    /// `cell` says what a cell shows, by row and column.
    pub fn new(
        id: impl Into<SharedString>,
        columns: Vec<TableColumn>,
        rows: usize,
        scroll: &TableScroll,
        cell: impl Fn(usize, usize, &mut Window, &mut App) -> TableCell + 'static,
    ) -> Self {
        Table {
            id: id.into(),
            columns: Rc::new(columns),
            rows,
            cell: Rc::new(cell),
            scroll: scroll.clone(),
            sorted: None,
            selected: None,
            on_sort: None,
            on_select: None,
            on_open: None,
            on_menu: None,
            on_remove: None,
            on_hover: None,
            at_once: false,
            labels: None,
            headless: false,
            row: size::TABLE_ROW,
            bar: None,
            about: None,
            whole: None,
            corner: None,
            page: None,
        }
    }

    /// What's in place of a row's cells, if anything: details of the row
    /// over it.
    pub fn whole(
        mut self,
        row: impl Fn(usize, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.whole = Some(Rc::new(row));
        self
    }

    /// Something to do with all rows, at the right end of the header. The last
    /// column's title has to leave the room.
    pub fn corner(mut self, corner: Option<AnyElement>) -> Self {
        self.corner = corner;
        self
    }

    /// As high as all of its rows, in a page that scrolls.
    pub fn within(mut self, page: Option<Page>) -> Self {
        self.page = page;
        self
    }

    /// Rows with pictures are higher.
    pub fn row_height(mut self, row: Pixels) -> Self {
        self.row = row;
        self
    }

    /// Each row is a bar too: this much of it (0 to 1) in `primary`, and
    /// after it this much in `mine`.
    pub fn bar(mut self, share: impl Fn(usize, &App) -> [f32; 2] + 'static) -> Self {
        self.bar = Some(Rc::new(share));
        self
    }

    /// What a row's colours mean, in a tooltip on it, where a cell has none of
    /// its own. The arrow keys go from row to row for it, also where rows
    /// can't be selected.
    pub fn about(mut self, f: impl Fn(usize, Tokens, &App) -> Option<Legend> + 'static) -> Self {
        self.about = Some(Rc::new(f));
        self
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

    /// The selected row. The view keeps it, as the rows may change places.
    pub fn selected(mut self, row: Option<usize>) -> Self {
        self.selected = row;
        self
    }

    /// A row was selected, with a click or from the keyboard.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    /// A row was opened: a double-click, or Enter on the selected one.
    pub fn on_open(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }

    /// One click opens a row: there's nothing to do with one but that.
    pub fn opens_at_once(mut self) -> Self {
        self.at_once = true;
        self
    }

    /// By the right button at a place in the window, or by a key: then under
    /// a row this high.
    pub fn on_menu(
        mut self,
        f: impl Fn(usize, Point<Pixels>, Option<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(f));
        self
    }

    /// Delete was pressed on the selected row.
    pub fn on_remove(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_remove = Some(Rc::new(f));
        self
    }

    /// What a screen reader calls a row. Without it, the first text in it.
    pub fn labels(mut self, f: impl Fn(usize, &App) -> Option<SharedString> + 'static) -> Self {
        self.labels = Some(Rc::new(f));
        self
    }

    /// Without the columns' titles, where the window has no room for them.
    pub fn headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// The pointer came over the rows, or left them: a good time to leave
    /// them in their places.
    pub fn on_hover(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }

    /// Scroll sideways until a column is in sight.
    fn show_column(&self, index: usize) {
        let handle = &self.scroll.columns;
        let before = self.columns[..index].iter();
        let left = before.fold(Pixels::ZERO, |sum, c| sum + c.width);
        let right = left + self.columns[index].width;
        let mut offset = handle.offset();
        let width = handle.bounds().size.width;
        offset.x = offset.x.min(width - right).max(-left).min(Pixels::ZERO);
        handle.set_offset(offset);
    }

    /// The same once the keyboard gets to something in it, `what`.
    fn follow_ring(&self, what: &str, index: usize, ring: bool, window: &mut Window, cx: &mut App) {
        let key = SharedString::from(format!("{}-{what}-{index}", self.id));
        let had = window.use_keyed_state(key, cx, |_, _| false);
        if ring != *had.read(cx) {
            had.update(cx, |had, _| *had = ring);
            if ring {
                self.show_column(index);
            }
        }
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
        let title = div().min_w_0().map(|d| match &column.tip {
            // Its own tooltip says more.
            Some(_) => d.truncate().child(column.title.clone()),
            None => {
                let id = SharedString::from(format!("{}-title-{index}", self.id));
                d.child(Truncated::new(id, column.title.clone()))
            }
        });
        let content = |d: gpui::Div| {
            if column.untitled {
                d.justify_center().children(caret)
            } else if column.right {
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
                .when_some(column.tip.clone(), |d, tip| d.legend(tip))
                .child(inside)
                .into_any_element();
        };
        let focus = window
            .use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&id, &focus, window, cx);
        let ring = frame::shows_ring(&focus, window);
        self.follow_ring("sight", index, ring, window, cx);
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
            .when_some(column.tip.clone(), |b, tip| b.legend(tip))
            .on_click(move |_, window, cx| on_sort(index, window, cx))
            .child(inside);
        cell_box(column)
            .relative()
            .child(button)
            .when(ring, |d| {
                // Inside: the header is against the table's edge.
                d.child(frame::edge_ring(color(t.border_primary)))
            })
            .into_any_element()
    }
}

/// The place of a cell, its header's included.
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

        let (columns, cell) = (self.columns.clone(), self.cell.clone());
        let (select, open) = (self.on_select.clone(), self.on_open.clone());
        let (menu, at_once) = (self.on_menu.clone(), self.at_once);
        let (labels, about) = (self.labels.clone(), self.about.clone());
        let table = self.id.clone();
        let (high, bar, whole) = (self.row, self.bar.clone(), self.whole.clone());
        let focus = window
            .use_keyed_state(id("focus"), cx, |_, cx| cx.focus_handle().tab_stop(true))
            .read(cx)
            .clone();
        let ring = frame::shows_ring(&focus, window);
        // Where the keys are, if it's only for the tooltips.
        let reads = self.about.is_some() && self.on_select.is_none();
        let own =
            window.use_keyed_state(id("read"), cx, |_, _| (None::<usize>, DrawnAt::default()));
        let (read, at) = own.read(cx).clone();
        let selected = match reads {
            true => read.filter(|_| ring),
            false => self.selected,
        };
        self.scroll.lit.set(selected);
        // One for each column's links, of which only the selected row's has
        // it.
        let links: Vec<FocusHandle> = (0..columns.len())
            .map(|i| {
                let key = id(&format!("link-{i}"));
                let own = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true));
                let focus = own.read(cx).clone();
                let ring = frame::shows_ring(&focus, window);
                self.follow_ring("link-sight", i, ring, window, cx);
                focus
            })
            .collect();
        let (rows, back) = (self.rows, focus.clone());
        let list = uniform_list(id("rows"), self.rows, move |range, window, cx| {
            // One row is drawn first to measure it.
            if range.len() > 1 || rows == 1 {
                if let Some(i) = links.iter().position(|f| f.is_focused(window)) {
                    let has = selected
                        .filter(|row| range.contains(row))
                        .is_some_and(|row| {
                            matches!(cell(row, i, window, cx), TableCell::Link { .. })
                        });
                    if !has {
                        // It's gone: the keys go to the table again.
                        let back = back.clone();
                        window.defer(cx, move |window, cx| back.focus(window, cx));
                    }
                }
            }
            range
                .map(|row| {
                    let on_menu = |menu: OnMenu| {
                        move |ev: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                            cx.stop_propagation();
                            menu(row, ev.position, None, window, cx)
                        }
                    };
                    if let Some(inside) = whole.as_ref().and_then(|w| w(row, window, cx)) {
                        return div()
                            .id(ElementId::NamedInteger(
                                format!("{table}-row").into(),
                                row as u64,
                            ))
                            .w_full()
                            .h(high)
                            .pr(size::SCROLLBAR)
                            // A field in it keeps the focus it just took.
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .when_some(menu.clone(), |d, menu| {
                                d.on_mouse_down(MouseButton::Right, on_menu(menu))
                            })
                            .child(inside);
                    }
                    let chosen = selected == Some(row);
                    let legend = about.as_ref().and_then(|f| f(row, t, cx));
                    let mut label = labels.as_ref().and_then(|f| f(row, cx));
                    label = label.or_else(|| legend.as_ref().map(Legend::spoken));
                    let cells: Vec<_> = columns
                        .iter()
                        .enumerate()
                        .map(|(i, column)| {
                            let place = cell_box(column)
                                .flex()
                                .items_center()
                                .when(column.right, |d| d.justify_end())
                                .px(size::S8);
                            let content = cell(row, i, window, cx);
                            if let (None, TableCell::Text(text) | TableCell::Link { text, .. }) =
                                (&label, &content)
                            {
                                label = Some(text.clone());
                            }
                            let secondary = matches!(content, TableCell::Secondary(_));
                            match content {
                                TableCell::Empty => place,
                                TableCell::Element(element) => place.child(element),
                                TableCell::Link { text, tip, url } => {
                                    let id = SharedString::from(format!("{table}-link-{row}-{i}"));
                                    let focus = chosen.then(|| links[i].clone());
                                    let text = div().truncate().child(text);
                                    place.child(NameLink::new(id, url, tip, text).focus(focus))
                                }
                                TableCell::Text(text) | TableCell::Secondary(text) => {
                                    let id = format!("{table}-cell-{row}-{i}");
                                    let text = Truncated::new(SharedString::from(id), text);
                                    // Too faint on a row that's lit up.
                                    let faint = secondary && !chosen;
                                    place.child(
                                        div()
                                            .min_w_0()
                                            .when(!column.right, |d| d.w_full())
                                            .when(faint, |d| {
                                                d.text_color(color(t.text_secondary))
                                                    .group_hover(ROW, |s| {
                                                        s.text_color(color(t.text))
                                                    })
                                            })
                                            .child(text),
                                    )
                                }
                            }
                        })
                        .collect();
                    let (select, open) = (select.clone(), open.clone());
                    div()
                        .id(ElementId::NamedInteger(
                            format!("{table}-row").into(),
                            row as u64,
                        ))
                        .group(ROW)
                        .role(Role::Row)
                        .aria_row_index(row)
                        .aria_selected(chosen)
                        .when_some(label, |d, label| d.aria_label(label))
                        .flex()
                        .w_full()
                        .h(high)
                        .pr(size::SCROLLBAR)
                        .hover(|s| s.bg(color(t.hover)))
                        .when(chosen, |d| d.bg(color(t.selected)))
                        .when(select.is_some() || open.is_some(), |d| {
                            d.active(|s| s.bg(color(t.pressed))).on_click(
                                move |ev: &ClickEvent, window, cx| {
                                    let f = match ev.click_count() {
                                        // The second of a double-click is
                                        // the first one's.
                                        2 if at_once => &None,
                                        _ if at_once => &open,
                                        2 => &open,
                                        _ => &select,
                                    };
                                    if let Some(f) = f {
                                        f(row, window, cx);
                                    }
                                },
                            )
                        })
                        .when_some(menu.clone(), |d, menu| {
                            d.on_mouse_down(MouseButton::Right, on_menu(menu))
                        })
                        .when_some(bar.as_ref(), |d, bar| {
                            d.relative().child(row_bar(bar(row, cx), chosen, t))
                        })
                        .map(|d| match legend {
                            Some(legend) if chosen && ring => d
                                .relative()
                                .child(where_drawn(at.clone()))
                                .child(tip_of_chosen(&legend, at.clone(), window, cx)),
                            // One is enough.
                            Some(legend) if !ring => d.relative().legend(legend),
                            _ => d,
                        })
                        .children(cells)
                })
                .collect()
        })
        .track_scroll(&self.scroll.rows)
        .size_full();

        let (rows, scroll) = (self.rows, self.scroll.clone());
        let (page_of, all) = (self.page.clone(), high * self.rows as f32);
        let read: OnRow = Rc::new(move |row, _, cx| {
            own.update(cx, |own, cx| {
                own.0 = Some(row);
                cx.notify();
            })
        });
        let select = self.on_select.clone().or(reads.then_some(read));
        let (open, whole) = (self.on_open.clone(), self.whole.clone());
        let (menu, remove) = (self.on_menu.clone(), self.on_remove.clone());
        let here = focus.clone();
        let keys = move |ev: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            // A field in a row has its own keys.
            let is_ours = here.is_focused(window);
            let key = ev.keystroke.key.as_str();
            if key == "menu" || (key == "f10" && ev.keystroke.modifiers.shift) {
                if let (Some(menu), Some(row), true) = (&menu, selected, is_ours) {
                    cx.stop_propagation();
                    let mut at = {
                        let handle = &scroll.rows.0.borrow().base_handle;
                        handle.bounds().origin + handle.offset()
                    };
                    at.y += high * (row + 1) as f32;
                    menu(row, at, Some(high), window, cx);
                }
                return;
            }
            if ev.keystroke.modifiers.modified() || rows == 0 || !is_ours {
                return;
            }
            let (top, page) = {
                let handle = &scroll.rows.0.borrow().base_handle;
                let rows = |height: Pixels| (height / high).floor().max(0.) as usize;
                match &page_of {
                    // The first that's whole under the header.
                    Some(page) => {
                        let past = (page.past(all) / high).ceil() as usize;
                        let sight = page.scroll.bounds().size.height - size::TABLE_ROW;
                        (past, rows(sight))
                    }
                    None => (rows(-handle.offset().y), rows(handle.bounds().size.height)),
                }
            };
            let page = page.max(1);
            // From the selected row; the first press selects the first in
            // sight.
            let choose = select.is_some();
            let from = if choose { selected } else { Some(top) };
            let step = |to: &dyn Fn(usize) -> usize| from.map_or(top, to);
            let to = match ev.keystroke.key.as_str() {
                "down" => step(&|row| row + 1),
                "up" => step(&|row| row.saturating_sub(1)),
                "pagedown" => step(&|row| row + page),
                "pageup" => step(&|row| row.saturating_sub(page)),
                "home" => 0,
                "end" => rows - 1,
                key @ ("left" | "right") => {
                    let mut offset = scroll.columns.offset();
                    let way = if key == "left" { 1. } else { -1. };
                    offset.x = (offset.x + size::COLUMN_STEP * way)
                        .max(-scroll.columns.max_offset().x)
                        .min(Pixels::ZERO);
                    scroll.columns.set_offset(offset);
                    cx.stop_propagation();
                    window.refresh();
                    return;
                }
                "enter" => {
                    if let (Some(open), Some(row)) = (&open, selected) {
                        cx.stop_propagation();
                        open(row, window, cx);
                    }
                    return;
                }
                "delete" => {
                    if let (Some(remove), Some(row)) = (&remove, selected) {
                        cx.stop_propagation();
                        remove(row, window, cx);
                    }
                    return;
                }
                _ => return,
            };
            let to = to.min(rows - 1);
            if let Some(page) = &page_of {
                let top = size::TABLE_ROW + high * to as f32;
                // Without a row that's selected, it's the first in sight.
                let sight = page.scroll.bounds().size.height - size::TABLE_ROW;
                let bottom = if select.is_some() { high } else { sight };
                page.show(top, top + bottom);
            }
            if let Some(select) = &select {
                // No further than it takes to see it.
                let strategy = if to < top {
                    ScrollStrategy::Top
                } else {
                    ScrollStrategy::Bottom
                };
                if page_of.is_none() && !(top..top + page).contains(&to) {
                    scroll.rows.scroll_to_item_strict(to, strategy);
                }
                // One that isn't of cells has nothing to read.
                let is_whole = reads && whole.as_ref().is_some_and(|w| w(to, window, cx).is_some());
                let to = match is_whole {
                    true if from.is_some_and(|from| from > to) => to.saturating_sub(1),
                    true if to + 1 < rows => to + 1,
                    true => to.saturating_sub(1),
                    false => to,
                };
                select(to, window, cx);
            } else if page_of.is_none() {
                scroll.rows.scroll_to_item_strict(to, ScrollStrategy::Top);
            }
            cx.stop_propagation();
            window.refresh();
        };
        let on_hover = self.on_hover.clone();
        // The bar along the bottom has its own place, under the rows.
        let wider = self.scroll.columns.max_offset().x > Pixels::ZERO;
        let bar = |axis: Scrollbar| axis.mode(ScrollbarMode::Always).viewport_from_layout();

        let corner = self.corner.map(|corner| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(size::SCROLLBAR + size::S8)
                .flex()
                .items_center()
                // Not on the title that's under it.
                .block_mouse_except_scroll()
                .child(corner)
        });
        let header = div()
            .relative()
            .flex()
            .flex_none()
            .h(size::TABLE_ROW)
            .pr(size::SCROLLBAR)
            .border_b_1()
            .border_color(color(t.divider))
            .text_color(color(t.text_secondary))
            .children(headers)
            .children(corner);
        // In a page it lies over the rows that went past it.
        let past = self.page.as_ref().map(|page| page.past(all));
        let headless = self.headless;
        let titles = if headless {
            Pixels::ZERO
        } else {
            size::TABLE_ROW
        };
        let (header, over) = match past {
            Some(past) => {
                let header = header
                    .absolute()
                    .top(past)
                    .left_0()
                    .right_0()
                    .bg(color(t.surface))
                    .block_mouse_except_scroll();
                (div().flex_none().h(size::TABLE_ROW), Some(header))
            }
            None => (header, None),
        };
        let alone = self.page.is_none();
        let across = if wider { size::SCROLLBAR } else { Pixels::ZERO };

        div()
            .relative()
            .w_full()
            .map(|d| match alone {
                true => d.h_full(),
                false => d.flex_none().h(size::TABLE_ROW + all + across),
            })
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
                            .relative()
                            .flex()
                            .flex_col()
                            .h_full()
                            .min_w_full()
                            .w(width)
                            .when(wider, |d| d.pb(size::SCROLLBAR))
                            .when(!headless, |d| d.child(header))
                            .child(
                                div()
                                    .id(id("body"))
                                    .role(Role::Table)
                                    .aria_row_count(self.rows)
                                    .when_some(on_hover, |d, f| {
                                        d.on_hover(move |over, window, cx| f(*over, window, cx))
                                    })
                                    .track_focus(&focus)
                                    .on_key_down(keys)
                                    .flex_1()
                                    .min_h_0()
                                    .child(list),
                            )
                            .children(over),
                    ),
            )
            // Over the rows, at the window's edge however far the columns
            // are scrolled.
            .children(alone.then(|| {
                div()
                    .absolute()
                    .top(titles)
                    .bottom(across)
                    .right_0()
                    .w(size::SCROLLBAR)
                    .child(bar(Scrollbar::vertical(&self.scroll.rows).id(id("down"))))
            }))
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
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }
}
