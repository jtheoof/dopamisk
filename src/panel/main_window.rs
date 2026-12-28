//! The Main Window: a list of the features in the dock's order, then
//! Settings, About and Quit (docs/design.md, Main Window). It's what
//! Dopamisk opens where there's no dock, and where the features are for the
//! keyboard, which the dock never takes.

use std::rc::Rc;

use gpui::{
    div, prelude::*, App, Context, ElementId, Entity, IntoElement, Keystroke, MouseButton, Render,
    ScrollHandle, SharedString, Window,
};
use gpui_component::{scroll::ScrollableElement as _, Icon};

use super::app::Panel;
use super::chrome::{self, over_corner, say_news, TitleIcon};
use super::history::is_hotkey;
use super::kit::{frame, frame::KeyPress, icons, Cut};
use super::theme::{color, size, text, tokens};
use super::windows::Own;
use crate::config::Config;
use crate::feed::News;

/// What the config keeps its size by, among those of the features.
pub const KEY: &str = "Main Window";

pub struct MainWindow {
    panel: Entity<Panel>,
    scroll: ScrollHandle,
    _subs: Vec<gpui::Subscription>,
}

impl MainWindow {
    pub fn new(panel: Entity<Panel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shared = panel.read(cx).shared.clone();
        let subs = vec![
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            // Which windows are open.
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.observe(&shared.status, |_, _, cx| cx.notify()),
            cx.observe(&shared.happened, |_, _, cx| cx.notify()),
            cx.observe(&shared.eve, |_, _, cx| cx.notify()),
            // The features' order, and what an Intel window shows, which its
            // number goes by.
            cx.observe(&shared.store, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, move |_, window, cx| {
                chrome::keep_size(KEY.into(), &shared, window, cx)
            }),
        ];
        MainWindow {
            panel,
            scroll: ScrollHandle::new(),
            _subs: subs,
        }
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let panel = self.panel.read(cx);
        let settings_open = panel.own_window(Own::Settings).is_some();
        let about_open = panel.own_window(Own::About).is_some();
        let update = panel.shared.status.read(cx).update.clone();
        let features: Vec<_> = (panel.ordered_features(cx).into_iter())
            .map(|f| (f.id, &f.screen, f.is_open()))
            .map(|(id, s, open)| (id, s.title(cx), s.icon(), s.news(cx), open))
            .collect();
        let line = || div().flex_none().h(size::LINE).bg(color(t.divider));

        let mut list = div()
            .id("main")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(size::S4)
            .p(size::NAV_INSET);
        for (id, title, icon, news, open) in features {
            let entry = Entry {
                news,
                open,
                ..Entry::new(("feature", id.0), title, icon)
            };
            let item = entry.on_press(&self.panel, move |p, cx| p.open_feature(id, cx));
            // Alt+Up and Alt+Down move it, here and in the dock.
            let panel = self.panel.clone();
            let row = div().flex().flex_col().flex_none().child(item);
            list = list.child(row.on_key_down(move |ev, _, cx| {
                let down = moves(&ev.keystroke, panel.read(cx).shared.config(cx));
                if let Some(down) = down {
                    cx.stop_propagation();
                    panel.update(cx, |p, cx| p.step_feature(id, down, cx));
                }
            }));
        }
        let settings = Entry {
            open: settings_open,
            ..Entry::new("settings", "Settings", Icon::new(icons::GEAR))
        };
        let about = Entry {
            open: about_open,
            ..Entry::new("about", "About", Icon::new(icons::ABOUT))
        };
        let quit = Entry::new("quit", "Quit", Icon::new(icons::QUIT));
        let list = list
            .child(line())
            .child(settings.on_press(&self.panel, |p, cx| p.open_own(Own::Settings, cx)))
            .child(about.on_press(&self.panel, |p, cx| p.open_own(Own::About, cx)))
            .child(line())
            .child(quit.on_release(&self.panel, Panel::quit));

        let bar = chrome::title_bar(
            "Dopamisk".into(),
            TitleIcon::Logo,
            None,
            None,
            |window, _| window.remove_window(),
            window,
            cx,
        );
        chrome::window_frame(window, cx)
            .child(bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&self.scroll),
            )
            .children(chrome::update_bar(update, &t))
            .children(chrome::resize_handles(window))
    }
}

/// Whether a key moves a feature down the list, or up, if it moves it: not
/// when it's a hotkey of Dopamisk's.
pub fn moves(key: &Keystroke, config: &Config) -> Option<bool> {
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

type Act = Rc<dyn Fn(&mut App)>;

/// An entry of the list, as the client's in the sidebar of its settings (EVE
/// 145722), but lower: 40 px high, 44 apart, a 24 px icon and the label at
/// header size. One whose window is open has a 1 px `selected-bar` on its
/// left edge. Keyboard focus: the ring around it, over the layout.
#[derive(IntoElement)]
struct Entry {
    id: ElementId,
    title: SharedString,
    icon: Icon,
    news: News,
    open: bool,
    act: Option<Act>,
    on_release: bool,
}

impl Entry {
    fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, icon: Icon) -> Self {
        Entry {
            id: id.into(),
            title: title.into(),
            icon,
            news: News::default(),
            open: false,
            act: None,
            on_release: false,
        }
    }

    /// What opens a window opens it on press: it's there sooner, and there's
    /// nothing to take back.
    fn on_press(
        mut self,
        panel: &Entity<Panel>,
        act: impl Fn(&mut Panel, &mut Context<Panel>) + 'static,
    ) -> Self {
        let panel = panel.clone();
        self.act = Some(Rc::new(move |cx| panel.update(cx, |p, cx| act(p, cx))));
        self
    }

    /// The rest once the button is up over it.
    fn on_release(
        mut self,
        panel: &Entity<Panel>,
        act: impl Fn(&mut Panel, &mut Context<Panel>) + 'static,
    ) -> Self {
        self.on_release = true;
        self.on_press(panel, act)
    }
}

impl RenderOnce for Entry {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(window, cx);
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keys = KeyPress::new(&self.id, &focus, window, cx);
        let ring = frame::shows_ring(&focus, window);
        let press = self.act.clone().filter(|_| !self.on_release);
        let key = press.clone();
        gpui_base::Button::new(self.id)
            .track_focus(&focus)
            .accessibility_label(say_news(&self.title, self.news))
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
            .text_color(color(t.text))
            // gpui keeps the pointer's last place once it left.
            .when(window.is_window_hovered(), |b| {
                b.hover(|s| s.bg(color(t.hover)))
            })
            .active(|s| s.bg(color(t.pressed)))
            .map(|b| keys.listen(b))
            .when(keys.down, |b| b.bg(color(t.pressed)))
            .when(self.open, |b| {
                let bar = div().absolute().left_0().top_0().bottom_0().w(size::LINE);
                b.child(bar.bg(color(t.selected_bar)))
            })
            .when(ring, |b| {
                b.child(frame::focus_ring(Cut::None, color(t.border_primary)))
            })
            .child(over_corner(self.icon.size(size::NAV_ICON), self.news, &t))
            .child(self.title)
            .when_some(press, |b, press| {
                b.capture_any_mouse_down(move |ev, _, cx| {
                    if ev.button == MouseButton::Left {
                        press(cx);
                    }
                })
            })
            .when_some(key, |b, key| {
                b.on_key_down(move |ev, _, cx| {
                    if frame::is_press(ev) {
                        key(cx);
                    }
                })
            })
            // Also a screen reader's press, of any of them.
            .when_some(self.act, |b, act| b.on_click(move |_, _, cx| act(cx)))
    }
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
