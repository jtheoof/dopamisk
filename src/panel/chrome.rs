//! The window's frame (docs/design.md, Window and Sidebar navigation): a
//! title bar with the icon, "Dopamisk" at title size, minimize and close,
//! the sidebar with a screen per item, the screen, and the action bar at
//! the bottom with the GitHub link and the version check's answer.
//! Dopamisk draws its own decorations (the title bar, a hairline border,
//! resize edges), on every desktop, as the client does.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::{
    canvas, div, img, prelude::*, AnyView, App, Bounds, ClickEvent, Context, CursorStyle,
    Decorations, Div, Entity, Image, ImageFormat, IntoElement, Keystroke, MouseButton, Render,
    ResizeEdge, ScrollHandle, SharedString, Tiling, Window, WindowBounds,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::app::Panel;
use super::history::{is_hotkey, Of, Walk};
use super::kit::frame::KeyPress;
use super::kit::{frame, icons, Button, ContextMenu, Cut, Groups, Note, Tip as _, Tone};
use super::theme::{color, font, size, text, tokens};
use super::tokens::Tokens;
use crate::config::Config;
use crate::feed::News;
use crate::version_check::UpdateStatus;

const REPO: &str = "https://github.com/jtheoof/dopamisk";

static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/icon.png").to_vec(),
    ))
});

pub struct Chrome {
    panel: Entity<Panel>,
    /// Each screen's view in this window, in sidebar order.
    views: Vec<AnyView>,
    /// How far each is scrolled: it stays so while another is shown.
    scrolls: Vec<ScrollHandle>,
    walk: Entity<Walk>,
    _subs: Vec<gpui::Subscription>,
}

impl Chrome {
    pub fn new(panel: Entity<Panel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (shared, count) = {
            let p = panel.read(cx);
            (p.shared.clone(), p.screens.len())
        };
        let walk = Walk::new(&panel, Of::Panel, window, cx);
        let views = (0..count)
            .map(|i| panel.update(cx, |p, cx| p.screens[i].view(&shared, window, cx)))
            .collect();

        let weak = panel.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            // `close` does it, once everything is saved.
            weak.update(cx, |p, cx| p.close(window, cx)).is_err()
        });

        let subs = vec![
            // The tint follows focus (EVE's "Only tint active window").
            cx.observe_window_activation(window, |chrome, _, cx| {
                cx.notify();
                // The dock shows which window has the focus.
                chrome.panel.update(cx, |_, cx| cx.notify());
            }),
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.observe(&shared.status, |_, _, cx| cx.notify()),
            cx.observe(&shared.happened, |_, _, cx| cx.notify()),
            // What an Intel window shows, which its number goes by, and the
            // features' order.
            cx.observe(&shared.store, |_, _, cx| cx.notify()),
            // Keep the window's size for next time.
            cx.observe_window_bounds(window, move |_, window, cx| {
                let Some((w, h)) = floating_size(window) else {
                    return;
                };
                let config = shared.config(cx);
                if (w, h) != (config.window_width, config.window_height) {
                    shared.edit(cx, move |c| {
                        c.window_width = w;
                        c.window_height = h;
                    });
                }
            }),
        ];
        Chrome {
            panel,
            views,
            // One each: copies of a handle scroll together.
            scrolls: (0..count).map(|_| ScrollHandle::new()).collect(),
            walk,
            _subs: subs,
        }
    }
}

impl Render for Chrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let panel = self.panel.read(cx);
        let active = panel.active;
        let items: Vec<(SharedString, Icon)> = panel
            .screens
            .iter()
            .map(|s| (s.title(cx), s.icon()))
            .collect();
        let fills = panel.screens[active].fills();
        let update = panel.shared.status.read(cx).update.clone();
        let features: Vec<_> = panel
            .ordered_features(cx)
            .into_iter()
            .map(|f| (f.id, &f.screen, f.is_open()))
            .map(|(id, s, open)| (id, s.title(cx), s.icon(), s.news(cx), open))
            .collect();

        let nav = div()
            .id("sidebar")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .flex_none()
            .gap(size::S4)
            .w(size::SIDEBAR)
            .h_full()
            .p(size::NAV_INSET)
            .bg(color(t.surface_raised))
            .border_r_1()
            .border_color(color(t.divider))
            .children(items.into_iter().enumerate().map(|(i, (title, icon))| {
                let mark = if i == active {
                    Mark::Selected
                } else {
                    Mark::None
                };
                let select = move |p: &mut Panel, cx: &mut Context<Panel>| p.pick(i, cx);
                nav_item(
                    ("nav", i),
                    title,
                    icon,
                    News::default(),
                    mark,
                    &self.panel,
                    select,
                    window,
                    cx,
                )
            }))
            .when(!features.is_empty(), |nav| {
                nav.child(div().flex_none().h(size::LINE).bg(color(t.divider)))
            })
            .children(features.into_iter().map(|(id, title, icon, news, open)| {
                let mark = if open { Mark::Open } else { Mark::None };
                let open = move |p: &mut Panel, cx: &mut Context<Panel>| p.open_feature(id, cx);
                let item = nav_item(
                    ("feature", id.0),
                    title,
                    icon,
                    news,
                    mark,
                    &self.panel,
                    open,
                    window,
                    cx,
                );
                // Alt+Up and Alt+Down move it, here and in the dock.
                let panel = self.panel.clone();
                let row = div().flex().flex_col().flex_none().child(item);
                row.on_key_down(move |ev, _, cx| {
                    let down = moves(&ev.keystroke, panel.read(cx).shared.config(cx));
                    if let Some(down) = down {
                        cx.stop_propagation();
                        panel.update(cx, |p, cx| p.step_feature(id, down, cx));
                    }
                })
            }));

        let view = self.views[active].clone();
        let view = if fills {
            div().size_full().child(view).into_any_element()
        } else {
            let scroll = &self.scrolls[active];
            let page = div().px(size::S24).py(size::S16).child(view);
            let page = div()
                .id(("screen", active))
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(page);
            let page = div().relative().size_full().child(page);
            page.vertical_scrollbar(scroll).into_any_element()
        };
        let body = div()
            .relative()
            .flex_1()
            .h_full()
            .min_w_0()
            .child(self.walk.clone())
            .child(view);

        let version = match update {
            // A status, not a label: sentence case.
            Some(UpdateStatus::UpToDate) => {
                Some(Note::new("Up to date", Tone::Positive).into_any_element())
            }
            Some(UpdateStatus::Outdated { version, url }) => Some(
                Button::new(
                    "update",
                    SharedString::from(format!("Get Version {version}")),
                )
                .primary()
                .tall()
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element(),
            ),
            None => None,
        };
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(size::S12)
            .px(size::S12)
            .py(size::S8)
            .bg(color(t.surface_header))
            .border_t_1()
            .border_color(color(t.divider))
            .children(version)
            .child(
                Button::new("github", "GitHub")
                    .icon(icons::GITHUB)
                    .tall()
                    .on_click(|_, _, cx| cx.open_url(REPO)),
            );

        let weak = self.panel.downgrade();
        let close = move |window: &mut Window, cx: &mut App| {
            // As the desktop's close: refused while a screen writes, to
            // the tray when "keep running in the tray" is on.
            if weak.update(cx, |p, cx| p.close(window, cx)).is_err() {
                window.remove_window();
            }
        };
        let bar = title_bar("Dopamisk".into(), TitleIcon::Logo, None, close, window, cx);
        window_frame(window, cx)
            .child(bar)
            .child(div().flex().flex_1().min_h_0().child(nav).child(body))
            .child(footer)
            .children(resize_handles(window))
    }
}

fn tiling(window: &Window) -> Option<Tiling> {
    match window.window_decorations() {
        Decorations::Client { tiling } => Some(tiling),
        Decorations::Server => None,
    }
}

/// A floating window's size, to open it so next time: not a maximized or
/// fullscreen one's. It's the content's, without the shadow GPUI Kit's
/// Root keeps round a client-decorated window (`bounds()` includes it, and
/// saving that grew the window each launch).
pub fn floating_size(window: &Window) -> Option<(u32, u32)> {
    let WindowBounds::Windowed(inner) = window.inner_window_bounds() else {
        return None;
    };
    let whole = |p: gpui::Pixels| f32::from(p).round() as u32;
    let (w, h) = (whole(inner.size.width), whole(inner.size.height));
    (w > 0 && h > 0).then_some((w, h))
}

/// A window of Dopamisk's, to fill from the top: the body's colours and
/// type, and a hairline round it where it isn't against a screen edge or
/// another window. Ends with [`resize_handles`], over the rest.
pub fn window_frame(window: &mut Window, cx: &mut App) -> Div {
    let t = tokens(window, cx);
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(color(t.surface))
        .font_family(font(cx))
        .text_size(text::BODY)
        .text_color(color(t.text))
        .when_some(tiling(window), |d, tiling| {
            d.border_color(color(t.border_field))
                .when(!tiling.top, |d| d.border_t_1())
                .when(!tiling.bottom, |d| d.border_b_1())
                .when(!tiling.left, |d| d.border_l_1())
                .when(!tiling.right, |d| d.border_r_1())
        })
}

/// What resizes a window with our own decorations: its edges.
pub fn resize_handles(window: &Window) -> Vec<gpui::AnyElement> {
    tiling(window).map(resize_edges).unwrap_or_default()
}

/// What's left of a window's title.
pub enum TitleIcon {
    /// Dopamisk's own.
    Logo,
    Glyph(Box<Icon>),
}

/// What a window's `⋮` opens. The window draws `menu` as its last child.
pub struct WindowMenu {
    pub menu: Entity<ContextMenu>,
    /// What's in it, as it is when it's opened.
    pub items: Box<dyn Fn(&App) -> Groups>,
}

/// The title bar: an icon and the window's title at title size. Dragging it
/// moves the window (right-click opens the desktop's window menu), and
/// its right end has the window's own menu if it has one, minimize and
/// close: Dopamisk draws its own decorations everywhere, as the client does.
pub fn title_bar(
    title: SharedString,
    icon: TitleIcon,
    menu: Option<WindowMenu>,
    close: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let t = tokens(window, cx);
    div()
        .id("title-bar")
        .flex()
        .flex_none()
        .items_center()
        .gap(size::S8)
        .h(size::WINDOW_HEADER)
        .pl(size::S12)
        .bg(color(t.surface_header))
        .border_b_1()
        .border_color(color(t.divider))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
        .on_mouse_down(MouseButton::Right, |ev, window, _| {
            window.show_window_menu(ev.position)
        })
        .child(match icon {
            TitleIcon::Logo => img(ICON.clone()).size(size::LOGO).into_any_element(),
            TitleIcon::Glyph(icon) => icon.size(size::LOGO).into_any_element(),
        })
        .child(
            div()
                .flex_1()
                .text_size(text::TITLE)
                .text_color(color(t.text_strong))
                .child(title),
        )
        .children(menu.map(|menu| menu_button(menu, window, cx)))
        .child(title_button(
            "minimize",
            "Minimize",
            Icon::new(icons::MINIMIZE),
            false,
            window,
            cx,
            |_, window, _| window.minimize_window(),
        ))
        .child(title_button(
            "close",
            "Close",
            Icon::new(icons::CLOSE),
            false,
            window,
            cx,
            move |_, window, cx| close(window, cx),
        ))
}

/// The `⋮`. While its menu is open that hears a press on it first, and
/// closes.
fn menu_button(of: WindowMenu, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let WindowMenu { menu, items } = of;
    let lit = menu.read(cx).is_open();
    // Where it's drawn, for the menu to open there.
    let place = Rc::new(Cell::new(Bounds::default()));
    let drawn = place.clone();
    let button = title_button(
        "window-menu",
        "Window Menu",
        Icon::new(icons::MENU),
        lit,
        window,
        cx,
        move |ev, window, cx| {
            let by_key = matches!(ev, ClickEvent::Keyboard(_));
            let (items, middle) = (items(cx), place.get().center());
            menu.update(cx, |menu, cx| {
                menu.open_for_window(items, middle, by_key, window, cx)
            });
        },
    );
    let measure = canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {});
    div()
        .id("window-menu-around")
        .relative()
        .flex_none()
        .h_full()
        .tip("Window Menu")
        .child(measure.absolute().inset_0())
        .child(button)
}

#[allow(clippy::too_many_arguments)]
fn title_button(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    lit: bool,
    window: &mut Window,
    cx: &mut App,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let t = tokens(window, cx);
    let focus = window
        .use_keyed_state(id, cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let keys = KeyPress::new(&id.into(), &focus, window, cx);
    let ring = frame::shows_ring(&focus, window);
    gpui_base::Button::new(id)
        .track_focus(&focus)
        .accessibility_label(label)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(size::TITLE_BUTTON)
        .h_full()
        .text_color(color(if lit { t.text_strong } else { t.text_secondary }))
        .when(lit, |b| b.bg(color(t.selected)))
        // gpui keeps the pointer's last place once it left.
        .when(window.is_window_hovered(), |b| {
            b.hover(|s| s.bg(color(t.hover)).text_color(color(t.text_strong)))
        })
        .active(|s| s.bg(color(t.pressed)))
        .map(|b| keys.listen(b))
        .when(keys.down, |b| b.bg(color(t.pressed)))
        // Not a drag of the title bar.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(ring, |b| {
            b.child(frame::focus_ring(Cut::None, color(t.border_primary)))
        })
        .child(Icon::new(icon).size(size::ICON))
        .on_click(move |ev, window, cx| action(ev, window, cx))
}

/// Thin strips along the window's free edges and corners that resize it.
fn resize_edges(tiling: Tiling) -> Vec<gpui::AnyElement> {
    use ResizeEdge::*;
    let e = size::RESIZE_EDGE;
    let free = |edge: ResizeEdge| match edge {
        Top => !tiling.top,
        Bottom => !tiling.bottom,
        Left => !tiling.left,
        Right => !tiling.right,
        TopLeft => !tiling.top && !tiling.left,
        TopRight => !tiling.top && !tiling.right,
        BottomLeft => !tiling.bottom && !tiling.left,
        BottomRight => !tiling.bottom && !tiling.right,
    };
    [
        Top,
        Bottom,
        Left,
        Right,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ]
    .into_iter()
    .filter(|edge| free(*edge))
    .map(|edge| {
        let strip = div().absolute().occlude();
        let strip = match edge {
            Top => strip.top_0().left_0().right_0().h(e),
            Bottom => strip.bottom_0().left_0().right_0().h(e),
            Left => strip.left_0().top_0().bottom_0().w(e),
            Right => strip.right_0().top_0().bottom_0().w(e),
            TopLeft => strip.top_0().left_0().size(e * 2.),
            TopRight => strip.top_0().right_0().size(e * 2.),
            BottomLeft => strip.bottom_0().left_0().size(e * 2.),
            BottomRight => strip.bottom_0().right_0().size(e * 2.),
        };
        let cursor = match edge {
            Top | Bottom => CursorStyle::ResizeUpDown,
            Left | Right => CursorStyle::ResizeLeftRight,
            TopLeft | BottomRight => CursorStyle::ResizeUpLeftDownRight,
            TopRight | BottomLeft => CursorStyle::ResizeUpRightDownLeft,
        };
        strip
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            })
            .into_any_element()
    })
    .collect()
}

/// Puts what's new in a window over the corner of its icon or button: how
/// much the player asked for, or a dot for other news. Neither moves
/// anything as it comes and goes.
pub fn over_corner(under: impl IntoElement, news: News, t: &Tokens) -> Div {
    let said = match news.asked {
        0 => None,
        n @ 1..=99 => Some(n.to_string()),
        _ => Some("99+".to_string()),
    };
    let dot = said.is_none() && news.others > 0;
    let count = said.map(|said| {
        div()
            .absolute()
            .top(-size::S4)
            .right(-size::S8)
            .px(size::S4)
            .h(size::CHECKBOX)
            .flex()
            .items_center()
            .whitespace_nowrap()
            .bg(color(t.primary))
            .text_size(text::DETAIL)
            // Dark on the accent, in every theme.
            .text_color(color(t.map_background))
            .child(said)
    });
    let dot = dot.then(|| {
        let dot = div().absolute().top_0().right_0().size(size::NEWS_DOT);
        dot.rounded_full().bg(color(t.primary))
    });
    div()
        .relative()
        .flex_none()
        .child(under)
        .children(count)
        .children(dot)
}

/// What a tooltip and a screen reader say of it: "Intel, 3 from your
/// alerts".
pub fn say_news(title: &str, news: News) -> SharedString {
    match (news.asked, news.others) {
        (0, 0) => title.to_string().into(),
        (0, _) => format!("{title}, other news").into(),
        (n, _) => format!("{title}, {n} from your alerts").into(),
    }
}

/// Whether a key moves a feature down the sidebar, or up, if it moves it:
/// not when it's a hotkey of Dopamisk's.
fn moves(key: &Keystroke, config: &Config) -> Option<bool> {
    let m = key.modifiers;
    if !m.alt || m.number_of_modifiers() != 1 {
        return None;
    }
    let (down, arrow) = match key.key.as_str() {
        "down" => (true, 108),
        "up" => (false, 103),
        _ => return None,
    };
    (!is_hotkey(arrow, config)).then_some(down)
}

/// How a sidebar item stands out.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    None,
    /// The screen shown.
    Selected,
    /// A feature whose window is open.
    Open,
}

/// A sidebar item, as the client's (EVE 145722): but lower: 40 px high, 44
/// apart,
/// inset 12 px in the sidebar, a 24 px icon and the label at header
/// size. Selected: the `selected` fill and a 1 px `selected-bar` on its
/// left edge, text `text-strong`. A feature whose window is open has the
/// bar alone. Keyboard focus: the ring around it, over the layout.
#[allow(clippy::too_many_arguments)]
fn nav_item(
    id: (&'static str, usize),
    title: SharedString,
    icon: Icon,
    news: News,
    mark: Mark,
    panel: &Entity<Panel>,
    press: impl Fn(&mut Panel, &mut Context<Panel>) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let t = tokens(window, cx);
    let selected = mark == Mark::Selected;
    let (on_press, on_key) = (press.clone(), press.clone());
    let focus = window
        .use_keyed_state(id, cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let ring = frame::shows_ring(&focus, window);
    let (panel, pressed, key_pressed) = (panel.clone(), panel.clone(), panel.clone());
    gpui_base::Button::new(id)
        .track_focus(&focus)
        .selected(selected)
        .accessibility_label(say_news(&title, news))
        .relative()
        .flex()
        .flex_none()
        .justify_start()
        .items_center()
        .gap(size::S12)
        .h(size::NAV_ROW - size::S4)
        .pl(size::S16)
        .pr(size::S8)
        .text_size(text::HEADER)
        .cursor_pointer()
        .text_color(color(if selected { t.text_strong } else { t.text }))
        .when(selected, |b| b.bg(color(t.selected)))
        // gpui keeps the pointer's last place once it left.
        .when(!selected && window.is_window_hovered(), |b| {
            b.hover(|s| s.bg(color(t.hover)))
        })
        .when(mark != Mark::None, |b| {
            b.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(size::LINE)
                    .bg(color(t.selected_bar)),
            )
        })
        .when(ring, |b| {
            b.child(frame::focus_ring(Cut::None, color(t.border_primary)))
        })
        .child(over_corner(icon.size(size::NAV_ICON), news, &t))
        .child(title)
        // On press, not release: the screen shows sooner, and there's
        // nothing to take back. The click, on release, is for a screen
        // reader's.
        .capture_any_mouse_down(move |ev, _, cx| {
            if ev.button == MouseButton::Left {
                pressed.update(cx, |p, cx| on_press(p, cx));
            }
        })
        .on_key_down(move |ev, _, cx| {
            if frame::is_press(ev) {
                key_pressed.update(cx, |p, cx| on_key(p, cx));
            }
        })
        .on_click(move |_, _, cx| panel.update(cx, |p, cx| press(p, cx)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_and_an_arrow_move_a_feature() {
        let mut config = Config::build_default(2560, 1440);
        config.enable_keyboard_buttons = false;
        let way = |key| moves(&Keystroke::parse(key).unwrap(), &config);
        assert_eq!(way("alt-down"), Some(true));
        assert_eq!(way("alt-up"), Some(false));
        for other in ["down", "alt-left", "ctrl-alt-up", "alt-shift-down"] {
            assert_eq!(way(other), None, "{other}");
        }
    }
}
