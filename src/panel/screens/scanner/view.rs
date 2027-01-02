//! Draws the scanner: the tabs, the pilots' table beside its totals, and
//! the parts of a d-scan.

use gpui::{
    div, prelude::*, uniform_list, AnyElement, App, Context, ElementId, Entity, FocusHandle, Hsla,
    IntoElement, Pixels, Render, ScrollHandle, SharedString, Subscription, Task,
    UniformListScrollHandle, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::{Content, Scan, Scanner};
use crate::eve_data;
use crate::panel::kit::{
    column, fit_column, flag, frame, icons, middle, picture, scroll_by_key, split_bar, Act,
    ActLine, Badge, Button, ButtonRow, FoldTitle, InputEvent, InputState, Legend, NameLink, Note,
    Radios, Spinner, Table, TableCell, TableColumn, TableScroll, Tabs, Tip as _, Tone, Truncated,
};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::intel_pictures::{look, Pictured};
use crate::panel::screens::intel_rows::{on_zkillboard, options_label};
use crate::panel::screens::Shared;
use crate::panel::theme::{self, color, size, text, tokens};
use crate::panel::tokens::{Rgb, Tokens, HELD_SHIP};
use crate::pilots;
use crate::pilots::groups::GroupId;
use crate::pilots::pictures::Picture;
use crate::pilots::stats::{Ship, Space, Stats, GROUPS};
use crate::pilots::tags::Mark;
use crate::pilots::Page;
use crate::scanner::dscan::{distance, DScan, Filter, Line, Section};
use crate::scanner::parse::Copied;
use crate::scanner::pilots::{parts, percent, Cell, Column, Pilot, Roster, Total, SHIPS};
use crate::scanner::thousands;
use crate::standings::sides;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The lines shown of a part of a d-scan that lists things one by one.
const LINES: usize = 100;
pub(super) const DSCAN_LINK: &str = "Generate dscan.info Link";
/// The same, for a scan that has one.
const DSCAN_LINK_AGAIN: &str = "Copy dscan.info Link";
/// Rows beyond those in sight, on either side, that get their pictures.
const AHEAD: usize = 10;
/// How strong `primary` is for each of [`GROUPS`]: the more there are, the
/// less one did.
const GROUP_INKS: [f32; GROUPS.len()] = [1., 0.7, 0.45, 0.25];
/// The group of a line: what's faint isn't on the lit up one.
pub(super) const LINE: &str = "line";

/// How far one looked into a scan.
#[derive(Default)]
struct Looked {
    scroll: TableScroll,
    /// The pilot selected, as an index in the roster.
    selected: Option<usize>,
    totals: UniformListScrollHandle,
    parts: ScrollHandle,
}

pub struct ScannerView {
    pub(super) state: Entity<Scanner>,
    /// The name to leave out, being typed.
    pub(super) name: Entity<InputState>,
    /// What the columns are moved by.
    pub(super) grips: HashMap<Column, FocusHandle>,
    /// The scan drawn last, by ID.
    shown: Option<u64>,
    /// How the others were left. A new one starts at its top.
    left: HashMap<u64, Looked>,
    looked: Looked,
    /// The table's columns and their widths, and whether the answers that
    /// came since may need them wider.
    widths: Vec<(Column, Pixels)>,
    stale: bool,
    /// The window has no room for whole names.
    narrow: bool,
    /// The rows of the table drawn last, and while it looks which are.
    drawn: Rc<RefCell<Vec<usize>>>,
    looking: Option<Task<()>>,
    /// How many pixels a side those have.
    side: u32,
    totals_focus: FocusHandle,
    parts_focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl ScannerView {
    pub fn new(
        state: Entity<Scanner>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            cx.observe(&state, |this, _, cx| {
                this.stale = true;
                cx.notify();
            }),
            cx.observe(&shared.store, |this, _, cx| {
                this.stale = true;
                cx.notify();
            }),
            // The pictures of ships.
            cx.observe(&shared.pilots, |this, _, cx| {
                let scan = this.state.read(cx).scan();
                if scan.is_some_and(|s| s.held.is_some()) || this.has_pilots(cx) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &name,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.leave_out(window, cx),
                    // The button greys out without a name.
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
        ];
        super::held::open_pictures(shared, cx);
        ScannerView {
            state,
            name,
            grips: (Column::ALL.into_iter())
                .map(|c| (c, cx.focus_handle().tab_stop(true)))
                .collect(),
            shown: None,
            left: HashMap::new(),
            looked: Looked::default(),
            widths: Vec::new(),
            stale: true,
            narrow: false,
            drawn: Rc::default(),
            looking: None,
            side: side(window),
            totals_focus: cx.focus_handle().tab_stop(true),
            parts_focus: cx.focus_handle().tab_stop(true),
            _subs: subs,
        }
    }

    /// Whether pilots are shown.
    pub(super) fn has_pilots(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        !state.options && roster(state).is_some()
    }

    /// A scan is as it was left, if it isn't the one that was shown.
    fn show(&mut self, id: u64, cx: &App) {
        if self.shown != Some(id) {
            let looked = self.left.remove(&id).unwrap_or_default();
            let before = std::mem::replace(&mut self.looked, looked);
            if let Some(before_id) = self.shown.replace(id) {
                self.left.insert(before_id, before);
            }
            let scans = &self.state.read(cx).scans;
            self.left.retain(|id, _| scans.iter().any(|s| s.id == *id));
            self.widths.clear();
            self.stale = true;
        }
    }

    pub(super) fn on(
        &self,
        f: impl Fn(&mut Scanner, &mut Context<Scanner>) + 'static,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |_, _, cx| state.update(cx, |s, cx| f(s, cx))
    }

    /// One line of help or detail, cut off where it doesn't fit.
    pub(super) fn secondary_line(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
    ) -> impl IntoElement {
        Secondary {
            id: id.into(),
            text: text.into(),
        }
    }

    /// The tabs and the window's buttons.
    fn top(&self, icons_only: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let titles: Vec<String> = state.scans.iter().map(Scan::title).collect();
        // No tab is the options'.
        let selected = if state.options {
            usize::MAX
        } else {
            state.active
        };
        let (select, close) = (self.state.clone(), self.state.clone());
        let button = |id: &'static str, icon: Icon, label: &'static str| {
            if icons_only {
                Button::icon_only(id, icon, label)
            } else {
                Button::new(id, label).icon(icon)
            }
        };
        let options = options_label(state.options);
        let share = self.state.clone();
        let scan = state.scan().filter(|_| !state.options);
        let has_link = scan.is_some_and(|s| s.link.is_some());
        let shares = match scan.map(|s| &s.copied) {
            _ if has_link => "It's on dscan.info already: this copies the same link again.",
            Some(Copied::Fleet { .. }) => {
                "Puts the whole fleet you copied on dscan.info, with its wings and squads and \
                 those you leave out here, and copies the link. Anyone with the link can see it."
            }
            Some(Copied::Pilots(_)) => {
                "Puts all the pilots you copied on dscan.info, also those you leave out here, \
                 and copies the link. Anyone with the link can see them."
            }
            _ => {
                "Puts the whole scan on dscan.info and copies the link. Anyone with the link \
                 can see it."
            }
        };
        let (sharing, copying) = scan.map(|s| (s.sharing, s.copying)).unwrap_or_default();
        // A link has just been made: the button still says what it did, with
        // what it does next after that.
        let (share_icon, share_label) = match has_link {
            true => (icons::COPY.into(), DSCAN_LINK_AGAIN),
            false => (icons::dscan_link(), DSCAN_LINK),
        };
        // An icon alone has to be named too.
        let shares = match icons_only {
            true => format!("{share_label}\n{shares}"),
            false => shares.to_string(),
        };
        // One at a time. The one at work says so itself.
        let at_work = state.says_making();
        let blocked = |act: Act| scan.is_none() || at_work && !act.is_busy();
        // Nothing may be over what went wrong, and they're right above it.
        let has_problem = state.problem.is_some();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S12)
            .px(size::S12)
            .py(size::S4)
            .child(
                div().flex_1().min_w_0().child(
                    Tabs::new("scans", titles)
                        .selected(selected)
                        .on_select(move |i, _, cx| select.update(cx, |s, cx| s.select(i, cx)))
                        .on_close(move |i, _, cx| close.update(cx, |s, cx| s.close(i, cx))),
                ),
            )
            .child(
                div().flex_none().child(
                    ButtonRow::new()
                        .button(
                            button("paste", icons::PASTE.into(), "Paste")
                                .focus(&state.paste_focus)
                                .on_click(self.on(Scanner::paste)),
                        )
                        .button(
                            button("copy-image", icons::COPY_IMAGE.into(), "Copy as Image")
                                .disabled(blocked(copying))
                                .act(copying, "Copying…", "Image Copied")
                                .on_click(move |_, window, cx| {
                                    share.update(cx, |s, cx| s.copy_image(window, cx))
                                }),
                        )
                        .button(
                            button("share", share_icon, share_label)
                                .room_for(DSCAN_LINK)
                                .turns()
                                .when(!has_problem, |b| b.tip(shares))
                                .disabled(blocked(sharing))
                                .act(sharing, "Generating…", "Link Copied")
                                .on_click(self.on(Scanner::share)),
                        )
                        .button(
                            button("options", icons::SETTINGS.into(), options)
                                .room_for(options_label(!state.options))
                                .selected(state.options)
                                .on_click(self.on(Scanner::toggle_options)),
                        ),
                ),
            )
    }

    /// The table's columns, as wide as their texts. While answers come
    /// in they only grow, so that nothing goes back and forth.
    fn measure(&mut self, window: &Window, cx: &App) {
        self.stale = false;
        let now = pilots::now();
        let state = self.state.read(cx);
        let Some(roster) = roster(state) else { return };
        let columns = state.columns(cx);
        let mut widths = Vec::new();
        for (i, &column) in columns.iter().enumerate() {
            if column == Column::Standing {
                widths.push((column, size::FLAG_COLUMN));
                continue;
            }
            // How wide what's drawn there gets, if it isn't words.
            let art = match column {
                Column::RecentShips | Column::TopShips if state.has_pictures(cx) => {
                    Some(size::CELL_PICTURE * SHIPS as f32 + size::S2 * (SHIPS - 1) as f32)
                }
                Column::GroupSize | Column::Space => Some(size::SPLIT_BAR),
                _ => None,
            };
            let ticker = self.narrow && is_group(column);
            // The words of all tags are wider than the one badge shown of them.
            let one_tag = self.narrow && column == Column::Tags;
            let drawn = art.is_some() || ticker || one_tag;
            let cells = roster.order.iter().filter(|_| !drawn).map(|&p| {
                let cell = roster.row_cell(&roster.pilots[p], &columns, i, now);
                SharedString::from(cell.text().to_string())
            });
            let mut width = fit_column(title(column, self.narrow), cells, window, cx);
            if let Some(art) = art {
                width = width.max(art + size::S8 * 2.);
            }
            if ticker {
                width = width.max(size::TICKER_COLUMN);
            }
            if column == Column::Tags {
                width = width.max(tags_column(roster, self.narrow, window, cx));
            }
            let before = self.widths.iter().find(|(c, _)| *c == column);
            widths.push((column, before.map_or(width, |(_, w)| width.max(*w))));
        }
        self.widths = widths;
    }

    fn pilots(&mut self, narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.narrow != narrow {
            self.narrow = narrow;
            self.widths.clear();
            self.stale = true;
        }
        if self.stale {
            self.measure(window, cx);
        }
        let state = self.state.read(cx);
        let Some(roster) = roster(state) else {
            return div().into_any_element();
        };
        if roster.order.is_empty() {
            return middle(
                "Nobody Left",
                ["Everyone in this scan is left out in the options."],
                window,
                cx,
            );
        }
        let (by, largest_first) = state.sort(cx);
        let columns: Vec<Column> = self.widths.iter().map(|(c, _)| *c).collect();
        let sorted = columns
            .iter()
            .position(|c| *c == by)
            .map(|i| (i, largest_first));
        let table_columns = self
            .widths
            .iter()
            .map(|&(column, width)| {
                let c = TableColumn::new(title(column, narrow), width);
                match column {
                    // Its title isn't there to be read.
                    Column::Standing => c.untitled().tip("Standing"),
                    _ if column.is_number() => c.right().tip(column.help()),
                    _ => c.tip(column.help()),
                }
            })
            .collect();
        let selected = self
            .looked
            .selected
            .and_then(|pilot| roster.order.iter().position(|&i| i == pilot));
        let now = pilots::now();
        let (draw, sort, open, hold, says) = (
            self.state.clone(),
            self.state.clone(),
            self.state.clone(),
            self.state.clone(),
            self.state.clone(),
        );
        let view = cx.weak_entity();
        let shown = columns.clone();
        self.drawn.borrow_mut().clear();
        let drawn = self.drawn.clone();
        let table = Table::new(
            "pilots",
            table_columns,
            roster.order.len(),
            &self.looked.scroll,
            move |row, col, window, cx| {
                if col == 0 {
                    drawn.borrow_mut().push(row);
                }
                let look = (&*window, &*cx);
                cell(draw.read(cx), row, &shown, col, now, narrow, look)
            },
        )
        .sorted(sorted)
        .on_sort(move |i, _, cx| {
            let column = columns[i];
            sort.update(cx, |s, cx| s.sort_by(column, cx))
        })
        .selected(selected)
        .on_select(move |row, _, cx| {
            let _ = view.update(cx, |this, cx| {
                let order = self::roster(this.state.read(cx)).map(|r| &r.order);
                this.looked.selected = order.and_then(|o| o.get(row).copied());
                cx.notify();
            });
        })
        .on_open(move |row, _, cx| {
            let pilot = self::roster(open.read(cx))
                .and_then(|r| r.pilots.get(*r.order.get(row)?)?.page(Column::Pilot));
            if let Some((page, _)) = pilot {
                cx.open_url(&page.url());
            }
        })
        .labels(move |row, cx| {
            let roster = self::roster(says.read(cx))?;
            let pilot = roster.pilots.get(*roster.order.get(row)?)?;
            Some(pilot.name.clone().into())
        })
        .on_hover(move |over, _, cx| hold.update(cx, |s, cx| s.hold(over, cx)));
        let t = tokens(window, cx);
        if narrow {
            let open = state.settings(cx).show_totals;
            let line = self.totals_line(roster, open, t);
            let totals = match open {
                false => line,
                true => self.totals(roster, Some(line), window, cx),
            };
            // A third at most: the table is what it's about.
            let most = window.viewport_size().height / 3.;
            let height = match open {
                false => size::TABLE_ROW,
                true => most.min(size::TOTALS_H).max(size::TABLE_ROW),
            };
            return div()
                .flex()
                .flex_col()
                .size_full()
                .child(div().flex_none().h(height).child(totals))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .border_t_1()
                        .border_color(color(t.divider))
                        .child(table),
                )
                .into_any_element();
        }
        let totals = self.totals(roster, None, window, cx);
        div()
            .flex()
            .size_full()
            .child(div().flex_1().min_w_0().h_full().child(table))
            .child(
                div()
                    .flex_none()
                    .w(size::TOTALS_W)
                    .h_full()
                    .border_l_1()
                    .border_color(color(t.divider))
                    .child(totals),
            )
            .into_any_element()
    }

    /// In a narrow window: how many pilots there are, and whom most of them
    /// fly for, as far as there's room. It opens the rest.
    fn totals_line(&self, roster: &Roster, open: bool, t: Tokens) -> AnyElement {
        const MOST: usize = 4;
        let state = self.state.clone();
        let of = match roster.alliances.is_empty() {
            true => &roster.corporations,
            false => &roster.alliances,
        };
        let one = |total: &Total| {
            div()
                .flex()
                .max_w_full()
                .min_w_0()
                .items_center()
                .h(size::TABLE_ROW)
                .child(
                    div()
                        .flex_none()
                        .child(flag(total.standing.map(|s| s.flag))),
                )
                .child(
                    div()
                        .min_w_0()
                        .ml(size::S8)
                        .truncate()
                        .child(total.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .ml(size::S4)
                        .child(thousands(total.count as u64)),
                )
        };
        // The first ends in "…" if it doesn't fit. Any other that doesn't is
        // on a line that's out of sight.
        let most = div()
            .flex()
            .flex_1()
            .flex_wrap()
            .justify_end()
            .min_w_0()
            .h(size::TABLE_ROW)
            .overflow_hidden()
            .gap_x(size::S16)
            .text_color(color(t.text))
            .when(!open, |d| d.children(of.iter().take(MOST).map(one)));
        let title = FoldTitle::new("totals-line", count(roster), open, move |cx| {
            state.update(cx, Scanner::toggle_totals)
        });
        let title = div().flex_1().min_w_0().child(title.trailing(most));
        let failed = roster.unanswered;
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(size::TABLE_ROW)
            .text_size(text::DETAIL)
            .child(title)
            .when(roster.waiting > 0, |d| {
                let left = format!("{} to look up", thousands(roster.waiting as u64));
                let spinner = div().id("waiting").px(size::S8).child(Spinner::new());
                d.child(spinner.tip(left))
            })
            // Opened, it has a line of its own.
            .when(!open && failed > 0 && roster.waiting == 0, |d| {
                d.child(self.retry(failed).small())
            })
            .into_any_element()
    }

    /// Asks again about those without an answer.
    fn retry(&self, failed: usize) -> Button {
        let failed = thousands(failed as u64);
        let ask = self.on(|s, cx| {
            if let Some(id) = s.scan().map(|s| s.id) {
                s.ask(id, cx);
                cx.notify();
            }
        });
        // As Assets' Reload: the line keeps its room.
        Button::icon_only("retry", icons::RELOAD, "Reload")
            .tip(format!("Ask again: {failed} without an answer"))
            .on_click(ask)
    }

    /// How many pilots there are, unless `line_above` says it, and of which
    /// alliances and corporations.
    fn totals(
        &self,
        roster: &Roster,
        line_above: Option<AnyElement>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let left_out = roster.left_out();
        let pilots = count(roster);
        let line = || {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(size::S8)
                .h(size::TABLE_ROW)
                .px(size::S12)
                .text_size(text::DETAIL)
        };
        let state = self.state.clone();
        let rows = total_rows(roster);
        let list = uniform_list("totals", rows, move |range, window, cx| {
            let t = tokens(window, cx);
            let Some(roster) = self::roster(state.read(cx)) else {
                return Vec::new();
            };
            range
                .map(|i| total_row(roster, i, t))
                .collect::<Vec<AnyElement>>()
        })
        .track_scroll(&self.looked.totals)
        .size_full();
        let failed = roster.unanswered;
        let first = line_above.unwrap_or_else(|| {
            let first = line().child(pilots).when(roster.waiting > 0, |d| {
                // There's no room for the words after those left out.
                let left = match (thousands(roster.waiting as u64), left_out) {
                    (n, 0) => format!("{n} to look up"),
                    (n, _) => n,
                };
                d.child(div().flex_1())
                    .child(div().text_color(color(t.text_secondary)).child(left))
                    .child(Spinner::new())
            });
            first.into_any_element()
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(first)
            .when(failed > 0 && roster.waiting == 0, |d| {
                let failed = format!("{} without an answer", thousands(failed as u64));
                d.child(
                    line()
                        .h_auto()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Truncated::new("failed", failed)),
                        )
                        .child(self.retry(roster.unanswered)),
                )
            })
            .child(
                self.area("totals-area", &self.totals_focus, window, cx)
                    .on_hover({
                        let state = self.state.clone();
                        move |over, _, cx| state.update(cx, |s, cx| s.hold_totals(*over, cx))
                    })
                    .on_key_down({
                        let handle = self.looked.totals.0.borrow().base_handle.clone();
                        move |ev, window, cx| scroll_by_key(&handle, ev, window, cx)
                    })
                    .child(list)
                    .vertical_scrollbar(&self.looked.totals),
            )
            .into_any_element()
    }

    /// Something that scrolls, with the arrows too once it has the focus.
    fn area(
        &self,
        id: &'static str,
        focus: &FocusHandle,
        window: &Window,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let ring = frame::shows_ring(focus, window);
        let border = color(tokens(window, cx).border_primary);
        div()
            .id(id)
            .track_focus(focus)
            .relative()
            .flex_1()
            .min_h_0()
            .when(ring, |d| d.child(frame::edge_ring(border)))
    }

    fn d_scan(
        &self,
        scan: &DScan,
        filter: Filter,
        sections: &[Section],
        width: Pixels,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let filters = [Filter::All, Filter::OnGrid, Filter::OffGrid];
        let state = self.state.clone();
        let ships = sections.iter().find(|s| s.title == "Ships");
        let shown = ships.map_or(0, |s| s.count.all);
        let ships = match shown {
            1 => "1 ship".to_string(),
            n => format!("{} ships", thousands(n as u64)),
        };
        let grid = match filter {
            Filter::All => "",
            Filter::OnGrid => " on grid",
            Filter::OffGrid => " off grid",
        };
        // A fleet left out by the filter is said.
        let more = match (filter, scan.ships() - shown) {
            (Filter::All, _) | (_, 0) => String::new(),
            (Filter::OnGrid, n) => format!(", {} more off grid", thousands(n as u64)),
            (Filter::OffGrid, n) => format!(", {} more on grid", thousands(n as u64)),
        };
        let what = match scan.system {
            Some(system) => format!("{ships}{grid}{more} in {system}"),
            None => format!("{ships}{grid}{more}"),
        };
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(size::S16)
            .px(size::S12)
            .pt(size::S8)
            .child(
                Radios::new("grid", ["All", "On Grid", "Off Grid"])
                    .selected(filters.iter().position(|f| *f == filter))
                    .on_select(move |i, _, cx| {
                        state.update(cx, |s, cx| s.set_filter(filters[i], cx))
                    }),
            )
            .child(div().text_color(color(t.text_secondary)).child(what));

        // Each part under the shortest column so far.
        let narrow = width < size::NARROW;
        let inner = width - size::S12 * 2.;
        let count = ((inner + size::S24) / (size::PART_MIN + size::S24)).floor();
        let count = (count.max(1.) as usize).min(sections.len().max(1));
        let mut stacks: Vec<(usize, Vec<AnyElement>)> = (0..count).map(|_| (0, vec![])).collect();
        for part in sections {
            let shortest = (0..count).min_by_key(|&i| stacks[i].0).unwrap_or(0);
            let stack = &mut stacks[shortest];
            let folded = self.state.read(cx).is_folded(part, narrow, cx);
            let lines = if folded { 0 } else { part.lines.len() };
            stack.0 += lines.min(LINES) + 2;
            stack.1.push(self.part(part, folded, scan, window, cx));
        }
        let stacks = stacks.into_iter().map(|(_, parts)| {
            column(size::S12)
                .flex_1()
                .flex_basis(Pixels::ZERO)
                .min_w_0()
                .children(parts)
        });
        let body = if sections.is_empty() {
            let text = match filter {
                Filter::OnGrid => "Nothing on grid.",
                Filter::OffGrid => "Nothing off grid.",
                Filter::All => "Nothing in this scan.",
            };
            div()
                .px(size::S12)
                .child(Note::new(text, Tone::Secondary))
                .into_any_element()
        } else {
            let handle = self.looked.parts.clone();
            self.area("parts-area", &self.parts_focus, window, cx)
                .on_key_down(move |ev, window, cx| scroll_by_key(&handle, ev, window, cx))
                .child(
                    div()
                        .id("parts")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.looked.parts)
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(size::S24)
                                .pl(size::S12)
                                .pr(size::S12 + size::SCROLLBAR)
                                .pb(size::S16)
                                .children(stacks),
                        ),
                )
                .vertical_scrollbar(&self.looked.parts)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(bar)
            .child(body)
            .into_any_element()
    }

    /// A part of a d-scan: its title and count, then its lines, unless it's
    /// folded.
    fn part(
        &self,
        part: &Section,
        folded: bool,
        scan: &DScan,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let t = tokens(window, cx);
        let (state, key) = (self.state.clone(), part.key());
        let title = FoldTitle::new(
            SharedString::from(format!("fold-{key}")),
            format!("{} ({})", part.title, thousands(part.count.all as u64)),
            !folded,
            move |cx| state.update(cx, |s, cx| s.fold(key.clone(), !folded, cx)),
        );
        let title = div().mx(-size::S8).pt(size::S8).child(title);
        if folded {
            return title.into_any_element();
        }
        // Under the title's words, not its caret.
        let indent = size::ICON_SMALL + size::S4;
        let hover = color(t.hover);
        let some_on_grid = |l: &Line| l.count.is_some_and(|c| c.on_grid > 0 && c.on_grid < c.all);
        let grids = part.lines.iter().any(some_on_grid);
        let far = part.lines.iter().any(|l| l.distance.is_some());
        let held = self.state.read(cx).scan().and_then(|s| s.held.as_ref());
        let held = held.filter(|_| part.title == "Ships");
        let now = pilots::now();
        let red = color(t.alarm);
        let line = |(i, line): (usize, &Line)| {
            let mark = held.and_then(|h| h.mark(&line.name, scan, now));
            // What's cut off, and what's said of it, are in its tooltip.
            let is_one_of = mark.as_ref().is_some_and(|m| m.is_one_of);
            // Dim words are too faint on the red.
            let is_marked = mark.is_some();
            let named = (!line.names.is_empty()).then(|| names(&line.names));
            let tip = mark
                .as_ref()
                .map(|m| m.tip.clone())
                .into_iter()
                .chain(named);
            let tip = tip.collect::<Vec<_>>().join("\n");
            let id = |what: &str| SharedString::from(format!("{}-{what}-{i}", part.title));
            let grid = line.count.filter(|_| some_on_grid(line));
            let amount = match (line.count, line.distance) {
                (Some(c), _) => thousands(c.all as u64),
                (None, Some(d)) => distance(d),
                (None, None) => String::new(),
            };
            div()
                .id(id("line"))
                .group(LINE)
                .flex()
                .items_center()
                .gap(size::S8)
                .h(size::TABLE_ROW)
                .pl(size::S8 + indent)
                .pr(size::S8)
                .mx(-size::S8)
                .text_size(text::DETAIL)
                .hover(|s| s.bg(hover))
                .when(!tip.is_empty(), |d| d.tip(tip))
                .when(mark.is_some(), |d| {
                    let edge = div().absolute().left_0().top_0().bottom_0();
                    d.relative()
                        .bg(color(t.alarmed(HELD_SHIP)))
                        .child(edge.w(size::HELD_EDGE).bg(red))
                })
                .child(match mark {
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .child(Truncated::new(id("name"), line.name.clone())),
                    Some(mark) => div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .gap(size::S12)
                        .child(div().flex_none().child(line.name.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(color(t.text_strong))
                                .child(mark.says),
                        ),
                })
                // The words on one of several need its room.
                .when(!line.detail.is_empty() && !is_one_of, |d| {
                    let (id, says) = (id("detail"), line.detail.clone());
                    let place = div().flex_1().min_w_0();
                    d.child(match is_marked {
                        true => place.child(Truncated::new(id, says)),
                        false => place.child(self.secondary_line(id, says)),
                    })
                })
                .when(grids, |d| {
                    let text = grid.map(|c| format!("{} on grid", thousands(c.on_grid as u64)));
                    d.child(
                        div()
                            .flex()
                            .flex_none()
                            .min_w(size::ON_GRID)
                            .justify_end()
                            .when(!is_marked, |d| d.text_color(color(t.text_secondary)))
                            .group_hover(LINE, |s| s.text_color(color(t.text)))
                            .children(text),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_end()
                        .min_w(if far { size::AMOUNT } else { size::S24 })
                        .child(amount),
                )
        };
        let more = part.lines.len().saturating_sub(LINES);
        let mass = part.mass.map(|kg| {
            // As wormholes give theirs.
            format!("{} t in all", thousands((kg / 1000.).round() as u64))
        });
        div()
            .flex()
            .flex_col()
            .child(title)
            .children(part.lines.iter().take(LINES).enumerate().map(line))
            .when(more > 0, |d| {
                let more = Note::new(format!("and {more} more"), Tone::Secondary);
                d.child(div().pl(indent).child(more))
            })
            .when_some(mass, |d, mass| {
                d.child(div().pl(indent).child(Note::new(mass, Tone::Secondary)))
            })
            .into_any_element()
    }

    fn empty(&self, window: &Window, cx: &App) -> AnyElement {
        let state = self.state.read(cx);
        let settings = state.settings(cx);
        let then = match (settings.watch_pilots, settings.watch_dscans) {
            _ if !state.can_watch() => {
                "Then press Paste: scans can't open by themselves on this desktop."
            }
            (true, true) => "The scan opens here by itself, or press Paste.",
            (true, false) => "Pilots open here by themselves. For a d-scan, press Paste.",
            (false, true) => "A d-scan opens here by itself. For pilots, press Paste.",
            (false, false) => "Then press Paste.",
        };
        let how = "In the game, click in Local's member list or the directional \
                   scanner's results, then press Ctrl+A and Ctrl+C.";
        middle("No Scans", [how, then], window, cx)
    }
}

fn roster(state: &Scanner) -> Option<&Roster> {
    match &state.scan()?.content {
        Content::Pilots { roster, .. } => Some(roster),
        Content::DScan { .. } => None,
    }
}

/// A cell of the pilots' table.
fn cell(
    state: &Scanner,
    row: usize,
    columns: &[Column],
    i: usize,
    now: i64,
    narrow: bool,
    (window, cx): (&Window, &App),
) -> TableCell {
    let shown = roster(state).and_then(|roster| {
        let pilot = roster.pilots.get(*roster.order.get(row)?)?;
        Some((roster, pilot))
    });
    let Some((roster, pilot)) = shown else {
        return TableCell::Empty;
    };
    let said = roster.row_cell(pilot, columns, i, now);
    match (columns[i], said) {
        (Column::Standing, said) if pilot.found().is_some() => {
            let words = match said {
                Cell::Text(words) => words,
                _ => (state.shared.standings.read(cx).known().no_standing()).into(),
            };
            let flag = flag(pilot.standing.map(|s| s.flag));
            TableCell::Element(flag.id(("standing", row)).tip(words).into_any_element())
        }
        (Column::Tags, Cell::Text(_)) if pilot.stats().is_some() => badges(
            row,
            pilot.stats().unwrap_or(&Stats::default()),
            narrow,
            window,
            cx,
        ),
        (column @ (Column::RecentShips | Column::TopShips), Cell::Text(_))
            if state.has_pictures(cx) =>
        {
            ship_pictures(state, row, column, pilot, window, cx)
        }
        (column @ (Column::GroupSize | Column::Space), Cell::Text(_)) => {
            split(row, column, pilot, window, cx)
        }
        (column, Cell::Text(text)) => match pilot.page(column) {
            Some((page, name)) => TableCell::Link {
                text: match group(pilot, column).filter(|_| narrow) {
                    None => text.into(),
                    Some(id) => ticker(state, id, text, cx),
                },
                tip: on_zkillboard(name).into(),
                url: page.url().into(),
            },
            None => TableCell::Text(text.into()),
        },
        (_, Cell::Empty) => TableCell::Empty,
        (_, other) => TableCell::Secondary(other.text().to_string().into()),
    }
}

/// Whether it names a corporation or an alliance, which have tickers.
fn is_group(column: Column) -> bool {
    matches!(column, Column::Corporation | Column::Alliance)
}

/// The column's title: "Corp." over tickers, which are no wider.
fn title(column: Column, narrow: bool) -> &'static str {
    match column {
        Column::Corporation if narrow => "Corp.",
        _ => column.title(),
    }
}

/// The corporation or alliance in a column.
fn group(pilot: &Pilot, column: Column) -> Option<GroupId> {
    let found = pilot.found()?;
    match column {
        Column::Corporation => Some(GroupId::Corporation(found.corporation.as_ref()?.id)),
        Column::Alliance => Some(GroupId::Alliance(found.alliance.as_ref()?.id)),
        _ => None,
    }
}

/// The ticker, or the `name` if EVE doesn't tell it.
fn ticker(state: &Scanner, id: GroupId, name: String, cx: &App) -> SharedString {
    let known = state.shared.pilots.read(cx);
    match known.group(id) {
        Some(group) => group.ticker.clone().into(),
        None if known.is_answered(id) => name.into(),
        None => "…".into(),
    }
}

fn ships_of(pilot: &Pilot, column: Column) -> &[Ship] {
    let ships = pilot.stats().map(|stats| match column {
        Column::RecentShips => &stats.recent_ships[..],
        Column::TopShips => &stats.top_ships[..],
        _ => &[],
    });
    let ships = ships.unwrap_or_default();
    &ships[..ships.len().min(SHIPS)]
}

/// How many pixels a side the picture of a ship has.
fn side(window: &Window) -> u32 {
    (f32::from(size::CELL_PICTURE) * window.scale_factor()).round() as u32
}

/// A pilot's ships, most flown first, with their names in a tooltip.
fn ship_pictures(
    state: &Scanner,
    row: usize,
    column: Column,
    pilot: &Pilot,
    window: &Window,
    cx: &App,
) -> TableCell {
    let t = tokens(window, cx);
    let (known, types) = (state.shared.pilots.read(cx), eve_data::types());
    let ships = ships_of(pilot, column).iter();
    let ships = ships.filter_map(|s| Some((s, types.get(s.type_id)?)));
    let (mut pictures, mut said) = (Vec::new(), Vec::new());
    for (ship, about) in ships {
        let there = match known.drawn(Picture::Item(ship.type_id), side(window)) {
            Drawn::There(there) => Some(there),
            Drawn::Nothing | Drawn::Waiting => None,
        };
        let ink = color(t.text_secondary);
        pictures.push(picture(there, size::CELL_PICTURE, icons::ship(), ink));
        let flown = thousands(u64::from(ship.kills + ship.losses));
        said.push(match ship.losses {
            0 => format!("{} {flown}", about.name),
            n => format!("{} {flown}, {} lost", about.name, thousands(n.into())),
        });
    }
    let said = said.join("\n");
    let cell = div()
        .id((column.key(), row))
        .flex()
        .items_center()
        .gap(size::S2)
        .children(pictures)
        .aria_label(said.replace('\n', ", "))
        .tip(said);
    TableCell::Element(cell.into_any_element())
}

/// What a pilot's kills are split by, as a bar. Its tooltip has the numbers,
/// the most first.
fn split(row: usize, column: Column, pilot: &Pilot, window: &Window, cx: &App) -> TableCell {
    let t = tokens(window, cx);
    let Some(stats) = pilot.stats() else {
        return TableCell::Empty;
    };
    let ink = |name: &str| -> Hsla {
        let group = GROUPS.iter().position(|(group, _)| *group == name);
        let space = Space::ALL.iter().find(|(space, _)| space.name() == name);
        match (group, space) {
            (Some(i), _) => color(t.primary).opacity(GROUP_INKS[i]),
            (None, Some((space, _))) => color(Rgb(space.color())),
            (None, None) => color(t.text_secondary),
        }
    };
    let mut parts = parts(column, stats);
    let all: u64 = parts.iter().map(|p| u64::from(p.1)).sum();
    let bar = split_bar((parts.iter()).map(|(name, n)| (ink(name), *n as f32 / all as f32)));
    parts.sort_by_key(|p| std::cmp::Reverse(p.1));
    let lines = parts.into_iter().map(|(name, n)| {
        let says = format!("{name}: {}, {}", percent(n, all), thousands(n.into()));
        (Some(ink(name)), says)
    });
    let says = Legend::new(column.title(), lines.collect());
    let cell = div()
        .id((column.key(), row))
        .flex()
        .items_center()
        .h_full()
        .aria_label(says.spoken())
        .child(bar)
        .legend(says);
    TableCell::Element(cell.into_any_element())
}

/// A pilot's tags, side by side: those there's room for, one in a narrow window, the greatest
/// threat first, and how many more. What they mean is in a tooltip.
fn badges(row: usize, stats: &Stats, narrow: bool, window: &Window, cx: &App) -> TableCell {
    let t = tokens(window, cx);
    let marks = stats.marks();
    let room = size::COLUMN_MAX - size::S8 * 2. - size::LINE;
    let mut fits = if narrow { 1 } else { marks.len() };
    fits = fits.min(marks.len());
    while fits > 1 {
        let more = match marks.len() - fits {
            0 => Pixels::ZERO,
            n => size::S4 + wide(format!("+{n}"), window, cx),
        };
        if badges_wide(&marks[..fits], window, cx) + more <= room {
            break;
        }
        fits -= 1;
    }
    let more = marks.len() - fits;
    let badges = marks.into_iter().take(fits);
    let cell = div()
        .id(("tags", row))
        .flex()
        .items_center()
        .gap(size::S4)
        .size_full()
        .children(badges.map(|m| Badge::new(m, m.label())))
        .when(more > 0, |d| {
            d.child(
                div()
                    .flex_none()
                    .text_color(color(t.text))
                    .child(format!("+{more}")),
            )
        })
        .tip(stats.explained().join("\n"));
    TableCell::Element(cell.into_any_element())
}

fn wide(text: String, window: &Window, cx: &App) -> Pixels {
    let mut style = window.text_style();
    style.font_family = theme::font(cx);
    let run = style.to_run(text.len());
    let line = window
        .text_system()
        .shape_line(text.into(), text::DETAIL, &[run], None);
    line.width
}

fn badges_wide(marks: &[Mark], window: &Window, cx: &App) -> Pixels {
    let gaps = size::S4 * marks.len().saturating_sub(1) as f32;
    marks.iter().fold(gaps, |sum, mark| {
        sum + wide(mark.label(), window, cx) + (size::S4 + size::LINE) * 2.
    })
}

/// How wide the tags' column is to be for the pilot with most of them.
fn tags_column(roster: &Roster, narrow: bool, window: &Window, cx: &App) -> Pixels {
    let pilots = roster.order.iter().map(|&i| &roster.pilots[i]);
    let tags: HashSet<Vec<Mark>> = pilots.filter_map(|p| Some(p.stats()?.marks())).collect();
    let widest = tags.iter().map(|marks| match (narrow, marks.len()) {
        (true, 2..) => {
            let more = wide(format!("+{}", marks.len() - 1), window, cx);
            badges_wide(&marks[..1], window, cx) + size::S4 + more
        }
        _ => badges_wide(marks, window, cx),
    });
    let widest = widest.fold(Pixels::ZERO, Pixels::max);
    (widest.ceil() + size::LINE + size::S8 * 2.).min(size::COLUMN_MAX)
}

/// The page of one of a kind, by its ID: a militia has none.
type PageOf = Option<fn(u64) -> Page>;

/// "15 pilots, 33 left out"
fn count(roster: &Roster) -> String {
    let pilots = match roster.order.len() {
        1 => "1 pilot".to_string(),
        n => format!("{} pilots", thousands(n as u64)),
    };
    match roster.left_out() {
        0 => pilots,
        n => format!("{pilots}, {} left out", thousands(n as u64)),
    }
}

/// The totals one under the other: each kind's title, then its lines,
/// and an empty one.
fn total_groups(roster: &Roster) -> impl Iterator<Item = (&'static str, &[Total], PageOf)> {
    [
        (
            "Alliances",
            &roster.alliances[..],
            Some(Page::Alliance as fn(u64) -> Page),
        ),
        (
            "Corporations",
            &roster.corporations[..],
            Some(Page::Corporation),
        ),
        ("Militias", &roster.militias[..], None),
    ]
    .into_iter()
    .filter(|(_, of, _)| !of.is_empty())
}

fn total_rows(roster: &Roster) -> usize {
    total_groups(roster).map(|(_, of, _)| of.len() + 2).sum()
}

fn total_row(roster: &Roster, mut i: usize, t: Tokens) -> AnyElement {
    let row = div()
        .flex()
        .w_full()
        .items_center()
        .gap(size::S8)
        .h(size::TABLE_ROW)
        .pl(size::S12)
        .pr(size::S12 + size::SCROLLBAR)
        .text_size(text::DETAIL);
    for (title, of, page) in total_groups(roster) {
        if i == 0 {
            let title = format!("{title} ({})", thousands(of.len() as u64));
            return row
                .text_color(color(t.text_secondary))
                .child(title)
                .into_any_element();
        }
        if let Some(total) = of.get(i - 1) {
            let id = SharedString::from(format!("{title}-{i}"));
            let text = SharedString::from(format!("{id}-name"));
            let name = match page {
                Some(page) => {
                    let (url, tip) = (page(total.id).url(), on_zkillboard(&total.name));
                    let name = div().truncate().child(total.name.clone());
                    NameLink::new(text.clone(), url, tip, name).into_any_element()
                }
                None => Truncated::new(text.clone(), total.name.clone()).into_any_element(),
            };
            return row
                .id(id)
                .hover(|s| s.bg(color(t.hover)))
                // A militia has none, and its place, to line up.
                .child({
                    let place = flag(total.standing.map(|s| s.flag));
                    let place = place.id(SharedString::from(format!("{text}-flag")));
                    place.when_some(total.standing, |d, s| d.tip(sides::words(s)))
                })
                .child(div().flex().flex_1().min_w_0().child(name))
                .child(div().flex_none().child(thousands(total.count as u64)))
                .into_any_element();
        }
        if i == of.len() + 1 {
            break;
        }
        i -= of.len() + 2;
    }
    row.into_any_element()
}

/// A few of the names given to the ships of a type, for its tooltip.
fn names(names: &[String]) -> String {
    const MOST: usize = 12;
    let mut text = names
        .iter()
        .take(MOST)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > MOST {
        text.push_str(&format!(" and {} more", names.len() - MOST));
    }
    text
}

/// See [`ScannerView::secondary_line`].
#[derive(IntoElement)]
struct Secondary {
    id: ElementId,
    text: SharedString,
}

impl RenderOnce for Secondary {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        div()
            // For the hover colour: without an ID, words don't get it.
            .id(self.id.clone())
            .text_color(color(t.text_secondary))
            .group_hover(LINE, |s| s.text_color(color(t.text)))
            .child(Truncated::new(self.id, self.text))
    }
}

impl Pictured for ScannerView {
    fn looking(&mut self) -> &mut Option<Task<()>> {
        &mut self.looking
    }

    fn drawn(&self) -> Vec<usize> {
        let mut drawn = self.drawn.borrow().clone();
        drawn.sort_unstable();
        drawn.dedup();
        drawn
    }

    /// Of the pilots in sight, then of some around them.
    fn want_pictures(&self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(roster) = roster(state).filter(|_| !state.options) else {
            return;
        };
        let mut rows = self.drawn();
        let (first, last) = (rows.first().copied(), rows.last().copied());
        if let (Some(first), Some(last)) = (first, last) {
            rows.extend(last + 1..=last + AHEAD);
            rows.extend(first.saturating_sub(AHEAD)..first);
        }
        let pilots = (rows.iter()).filter_map(|&row| roster.pilots.get(*roster.order.get(row)?));
        let columns = state.columns(cx);
        let mut wanted: Vec<(Picture, u32)> = Vec::new();
        let mut groups: Vec<GroupId> = Vec::new();
        let has_pictures = state.has_pictures(cx);
        for pilot in pilots {
            for id in columns.iter().filter_map(|c| group(pilot, *c)) {
                if self.narrow && !groups.contains(&id) {
                    groups.push(id);
                }
            }
            if !has_pictures {
                continue;
            }
            for ship in columns.iter().flat_map(|c| ships_of(pilot, *c)) {
                let ship = (Picture::Item(ship.type_id), self.side);
                if !wanted.contains(&ship) {
                    wanted.push(ship);
                }
            }
        }
        let pilots = state.shared.pilots.clone();
        pilots.update(cx, |known, cx| {
            if let Some(missing) =
                known.missing_groups_and_pictures(Viewer::Scanner, groups, wanted)
            {
                known.want(Viewer::Scanner, missing, cx);
            }
        });
    }
}

impl Render for ScannerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let width = window.viewport_size().width;
        let narrow = width < size::NARROW;
        let state = self.state.read(cx);
        let problem = state.problem.clone();
        let options = state.options;
        // What's made of a scan that isn't shown: its button can't say it.
        let shown = state.scan().map(|s| s.id).filter(|_| !options);
        let others = state.scans.iter().filter(|s| Some(s.id) != shown);
        let mut elsewhere = others.flat_map(|s| {
            let link = (s.sharing, "Generating the link…", "Link copied.");
            [link, (s.copying, "Copying the image…", "Image copied.")]
        });
        let elsewhere = elsewhere.find(|(act, ..)| *act != Act::Ready);
        let scan = state.scan().map(|s| (s.id, &s.content));
        let pilots = matches!(scan, Some((_, Content::Pilots { .. })));
        let id = scan.map(|(id, _)| id);
        if let Some(id) = id {
            self.show(id, cx);
        }
        let body = if options {
            self.options(narrow, window, cx).into_any_element()
        } else if pilots {
            self.pilots(narrow, window, cx)
        } else {
            match self.state.read(cx).scan().map(|s| &s.content) {
                Some(Content::DScan {
                    scan,
                    filter,
                    sections,
                }) => self.d_scan(scan, *filter, sections, width, window, cx),
                _ => self.empty(window, cx),
            }
        };
        let held = self.held(width < size::TAB_LABELS, window, cx);
        self.side = side(window);
        match self.has_pilots(cx) {
            true => look(self, cx),
            false => self.ask_ships(window, cx),
        }
        let says = match (problem, elsewhere) {
            (Some(problem), _) => {
                let problem = Note::new(problem, Tone::Negative);
                Some(div().px(size::S8).child(problem).into_any_element())
            }
            (None, Some((act, busy, done))) => {
                Some(ActLine::new("elsewhere", act, busy, done).into_any_element())
            }
            (None, None) => None,
        };
        let says = says.map(|says| {
            div()
                .absolute()
                .top_0()
                .right_0()
                .max_w_full()
                .bg(color(t.surface_tooltip))
                .child(says)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.top(width < size::TAB_LABELS, cx))
            .children(held)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(color(t.divider))
                    .child(body)
                    .children(says),
            )
    }
}
