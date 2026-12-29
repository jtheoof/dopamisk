//! The frame of Dopamisk's windows (docs/design.md, Window): the title bar,
//! a hairline border and the edges that resize it. Dopamisk draws its own
//! decorations, on every desktop, as the client does.
//!
//! And Settings: its tabs are in the title bar, the one picked fills the
//! rest.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::{
    canvas, div, img, prelude::*, AnyElement, AnyView, App, Bounds, ClickEvent, Context,
    CursorStyle, Decorations, Div, Entity, Image, ImageFormat, IntoElement, MouseButton, Pixels,
    Render, ResizeEdge, ScrollHandle, SharedString, Tiling, Window, WindowBounds,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::Icon;

use super::app::Panel;
use super::history::{Of, Walk};
use super::kit::frame::KeyPress;
use super::kit::{frame, icons, Button, ContextMenu, Cut, Groups, MenuItem, Tabs, Tip as _};
use super::screens::Shared;
use super::theme::{color, font, size, text, tokens};
use super::tokens::Tokens;
use super::windows::Own;
use crate::feed::News;
use crate::version_check::UpdateStatus;

static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/icon.png").to_vec(),
    ))
});

pub struct Chrome {
    panel: Entity<Panel>,
    /// Each tab's view in this window.
    views: Vec<AnyView>,
    /// How far each is scrolled: it stays so while another is shown.
    scrolls: Vec<ScrollHandle>,
    walk: Entity<Walk>,
    menu: Entity<ContextMenu>,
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
            // `close_settings` does it, once everything is saved.
            weak.update(cx, |p, cx| p.close_settings(window, cx))
                .is_err()
        });

        let menu = cx.new(|cx| ContextMenu::new(window, cx));
        let subs = vec![
            // The `⋮` is lit while it's open.
            cx.observe(&menu, |_, _, cx| cx.notify()),
            // The tint follows focus (EVE's "Only tint active window").
            cx.observe_window_activation(window, |chrome, _, cx| {
                cx.notify();
                // The dock shows which window has the focus.
                chrome.panel.update(cx, |_, cx| cx.notify());
            }),
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.observe(&shared.status, |_, _, cx| cx.notify()),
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
            menu,
            _subs: subs,
        }
    }
}

impl Render for Chrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let panel = self.panel.read(cx);
        let active = panel.active;
        let labels: Vec<SharedString> = panel.screens.iter().map(|s| s.title(cx)).collect();
        let fills = panel.screens[active].fills();
        let update = panel.shared.status.read(cx).update.clone();
        let leaving = panel.leaving.clone();

        let view = self.views[active].clone();
        let view = if fills {
            div().size_full().child(view).into_any_element()
        } else {
            let scroll = &self.scrolls[active];
            let page = div().p(size::S16).child(view);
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
            .min_h_0()
            .child(self.walk.clone())
            .child(view);

        let weak = self.panel.downgrade();
        let close = move |window: &mut Window, cx: &mut App| {
            // As the desktop's close: refused while a screen writes, to
            // the tray when "keep running in the tray" is on.
            if weak
                .update(cx, |p, cx| p.close_settings(window, cx))
                .is_err()
            {
                window.remove_window();
            }
        };
        let picks = self.panel.clone();
        let tabs = Tabs::new("settings", labels)
            .in_header()
            .selected(active)
            .on_select(move |i, _, cx| picks.update(cx, |p, cx| p.pick(i, cx)));
        let main = self.panel.clone();
        let menu = WindowMenu {
            menu: self.menu.clone(),
            items: Box::new(move |_| {
                let open = |own| {
                    let panel = main.clone();
                    move |_: &mut Window, cx: &mut App| {
                        panel.update(cx, |p, cx| p.open_own(own, cx))
                    }
                };
                vec![vec![
                    MenuItem::new("Open Main Window", open(Own::Main)),
                    MenuItem::new("About", open(Own::About)).icon(icons::ABOUT),
                ]]
            }),
        };
        let bar = title_bar(
            "Settings".into(),
            TitleIcon::Glyph(Box::new(Icon::new(icons::GEAR))),
            Some(tabs.into_any_element()),
            Some(menu),
            close,
            window,
            cx,
        );
        window_frame(window, cx)
            .child(bar)
            .child(body)
            .children(update_bar(update, &t))
            .child(self.menu.clone())
            .children(leaving)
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

/// Keep a window's size for the next time, under `key`.
pub fn keep_size(key: SharedString, shared: &Shared, window: &Window, cx: &mut App) {
    let Some(size) = floating_size(window) else {
        return;
    };
    if shared.config(cx).windows.get(&*key) != Some(&size) {
        shared.edit(cx, move |c| {
            c.windows.insert(key.to_string(), size);
        });
    }
}

/// At the bottom of a window while there's a newer version: the button to
/// get it.
pub fn update_bar(update: Option<UpdateStatus>, t: &Tokens) -> Option<Div> {
    let Some(UpdateStatus::Outdated { version, url }) = update else {
        return None;
    };
    let get = Button::new(
        "update",
        SharedString::from(format!("Get Version {version}")),
    );
    let get = get.primary().tall();
    let bar = div()
        .flex()
        .flex_none()
        .justify_end()
        .px(size::S12)
        .py(size::S8)
        .bg(color(t.surface_header))
        .border_t_1()
        .border_color(color(t.divider));
    Some(bar.child(get.on_click(move |_, _, cx| cx.open_url(&url))))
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
pub fn resize_handles(window: &Window) -> Vec<AnyElement> {
    tiling(window).map(resize_edges).unwrap_or_default()
}

/// Dopamisk's icon.
pub fn logo(size: Pixels) -> impl IntoElement {
    img(ICON.clone()).flex_none().size(size)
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

/// The title bar: an icon, the window's title at title size, and its tabs if
/// they're here. Dragging it
/// moves the window (right-click opens the desktop's window menu), and
/// its right end has the window's own menu if it has one, minimize and
/// close: Dopamisk draws its own decorations everywhere, as the client does.
pub fn title_bar(
    title: SharedString,
    icon: TitleIcon,
    tabs: Option<AnyElement>,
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
            TitleIcon::Logo => logo(size::LOGO).into_any_element(),
            TitleIcon::Glyph(icon) => icon.size(size::LOGO).into_any_element(),
        })
        .when(!title.is_empty(), |d| {
            d.child(
                div()
                    .flex_none()
                    .text_size(text::TITLE)
                    .text_color(color(t.text_strong))
                    .child(title),
            )
        })
        .child(div().flex_1().min_w_0().flex().children(tabs.map(|tabs| {
            // A press of a tab doesn't drag the window; beside them it does.
            div()
                .min_w_0()
                .pl(size::S8)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(tabs)
        })))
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
fn resize_edges(tiling: Tiling) -> Vec<AnyElement> {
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
/// much the player asked for, or all of it, or a dot for other news. Neither moves
/// anything as it comes and goes.
pub fn over_corner(under: impl IntoElement, news: News, t: &Tokens) -> Div {
    let said = match news.asked + news.new {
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
    if news.new > 0 {
        return format!("{title}, {} new", news.new).into();
    }
    match (news.asked, news.others) {
        (0, 0) => title.to_string().into(),
        (0, _) => format!("{title}, other news").into(),
        (n, _) => format!("{title}, {n} from your alerts").into(),
    }
}
