//! About Dopamisk: its version, whether there's a newer one, where it comes
//! from and whose work it builds on.

use gpui::{div, prelude::*, App, Context, Entity, IntoElement, Render, ScrollHandle, Window};
use gpui_component::scroll::ScrollableElement as _;

use super::app::Panel;
use super::chrome::{self, TitleIcon};
use super::kit::{column, icons, row, Button, Link, Note, Tone};
use super::theme::{color, size, text, tokens};
use crate::version_check::{UpdateStatus, CURRENT_VERSION};

const REPO: &str = "https://github.com/jtheoof/dopamisk";
const LICENCE: &str = "https://github.com/jtheoof/dopamisk/blob/master/LICENSE.md";
const NICOTINE: &str = "https://github.com/isomerc/nicotine";
const RIFT: &str = "https://riftforeve.online";

pub struct About {
    panel: Entity<Panel>,
    scroll: ScrollHandle,
    _subs: Vec<gpui::Subscription>,
}

impl About {
    pub fn new(panel: Entity<Panel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let status = panel.read(cx).shared.status.clone();
        let subs = vec![
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            // The version check's answer.
            cx.observe(&status, |_, _, cx| cx.notify()),
        ];
        About {
            panel,
            scroll: ScrollHandle::new(),
            _subs: subs,
        }
    }
}

impl Render for About {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let update = self.panel.read(cx).shared.status.read(cx).update.clone();
        let latest = matches!(update, Some(UpdateStatus::UpToDate))
            .then(|| Note::new("Up to date", Tone::Positive).dense());
        let name = column(size::S4)
            .child(
                div()
                    .text_size(text::TITLE)
                    .text_color(color(t.text_strong))
                    .child("Dopamisk"),
            )
            .child(
                row()
                    .child(Note::new(format!("Version {CURRENT_VERSION}"), Tone::Normal).dense())
                    .children(latest),
            );
        // Whose work, and what of it is in Dopamisk.
        let thanks = |link: Link, says: &'static str| {
            row()
                .text_size(text::BODY)
                .child(link)
                .child(Note::new(says, Tone::Secondary).dense())
        };
        let page = column(size::S16)
            .p(size::S24)
            .child(
                row()
                    .gap(size::S16)
                    .child(chrome::logo(size::ABOUT_LOGO))
                    .child(name),
            )
            .child(Note::new("A free companion for EVE Online on Linux.", Tone::Normal).dense())
            .child(
                column(size::S8)
                    .child(thanks(
                        Link::new("nicotine", NICOTINE).label("Nicotine"),
                        "by Isomerc: Dopamisk began as a fork of it",
                    ))
                    .child(thanks(
                        Link::new("rift", RIFT).label("Rift"),
                        "by Nohus: parts of Dopamisk were inspired by it",
                    ))
                    .child(thanks(
                        Link::new("licence", LICENCE).label("MIT License"),
                        "for Dopamisk, and what it has of both",
                    )),
            )
            .child(
                row().child(
                    Button::new("github", "GitHub")
                        .icon(icons::GITHUB)
                        .on_click(|_, _, cx: &mut App| cx.open_url(REPO)),
                ),
            );
        let bar = chrome::title_bar(
            "About".into(),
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
                    .child(
                        div()
                            .id("about")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(page),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .children(chrome::update_bar(update, &t))
            .children(chrome::resize_handles(window))
    }
}
