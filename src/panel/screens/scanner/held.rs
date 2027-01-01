//! The line over a d-scan copied while one of my characters was held: who
//! holds them, and the tackled alert's two texts to copy. It belongs to
//! the scan. Nothing is sent or shared but by a click.

use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, AnyElement, ClipboardItem, Context,
    FontWeight, SharedString, Window,
};

use super::view::ScannerView;
use super::{Content, Scan, Scanner};
use crate::panel::kit::{icons, picture, Act, Button, ButtonRow, Link, Truncated};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::screens::Shared;
use crate::panel::theme::{color, size, text, tokens};
use crate::panel::tokens::HELD_LINE;
use crate::pilots;
use crate::pilots::pictures::Picture;
use crate::scanner::clipboard::{Clipboard, Put};
use crate::tackled::held::{exactly, Held};
use crate::tackled::message::To;
use crate::tackled::Ship;

/// Seconds count in it.
const TICK: Duration = Duration::from_secs(1);
const EDGE: f32 = 0.4;
/// The edge of one where nothing is new.
const QUIET: f32 = 0.5;

impl Scanner {
    /// Who's held where `scan` was made, if it's a d-scan of just now.
    pub(super) fn held_in(
        &self,
        content: &Content,
        copied_by: Option<&str>,
        cx: &gpui::App,
    ) -> Option<Held> {
        let Content::DScan { scan, .. } = content else {
            return None;
        };
        let tackled = self.shared.tackled.read(cx);
        tackled.held(copied_by, scan.system, cx)
    }

    /// While a scan has such a line, see each second what became of them.
    pub(super) fn follow_held(&mut self, cx: &mut Context<Self>) {
        if self.scans.iter().all(|s| s.held.is_none()) {
            self.held_task = None;
            return;
        }
        if self.held_task.is_some() {
            return;
        }
        self.held_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let goes_on = this.update(cx, |s, cx| {
                let now = pilots::now();
                let before = s.said_of_held(now - 1);
                let tackled = s.shared.tackled.read(cx);
                for held in s.scans.iter_mut().filter_map(|s| s.held.as_mut()) {
                    tackled.follow(held);
                }
                if s.said_of_held(now) != before {
                    cx.notify();
                }
                s.scans.iter().any(|s| s.held.is_some())
            });
            if !goes_on.unwrap_or(false) {
                let _ = this.update(cx, |s, _| s.held_task = None);
                break;
            }
        }));
    }

    /// All that can change in the line shown.
    fn said_of_held(&self, now: i64) -> Option<(Held, String, Option<String>)> {
        let scan = self.scan().filter(|_| !self.options)?;
        let held = scan.held.as_ref()?;
        Some((held.clone(), held.when(now), shared_ago(scan, now)))
    }

    fn close_held(&mut self, cx: &mut Context<Self>) {
        if let Some(scan) = self.scans.get_mut(self.active) {
            scan.held = None;
            cx.notify();
        }
    }

    /// Put the tackled alert's text on the clipboard, for the player to
    /// paste. The link in it is to this scan, and only if it's shared.
    fn copy_held(&mut self, to: To, cx: &mut Context<Self>) {
        let Some(scan) = self.scan() else { return };
        let Some(held) = &scan.held else { return };
        let (id, link) = (scan.id, scan.link.as_ref().map(|l| l.url.clone()));
        let known = held.known(link, pilots::now());
        let text = self.shared.tackled.read(cx).message(&known, to, cx);
        let told = scan.told.filter(|(which, _)| *which == to);
        let act = told.map(|(_, act)| act).unwrap_or_default().begin();
        self.copies_anew();
        if let Some(scan) = self.scan_mut(id) {
            scan.told = Some((to, act));
        }
        let texts = self.shared.copying.read(cx).texts();
        texts.fetch_add(1, Ordering::Relaxed);
        cx.notify();
        let asking = self.clipboard.as_ref().map(Clipboard::asking);
        let words = text.clone();
        let put = cx.background_spawn(async move {
            asking.is_some_and(|a| a.put(Put::Text(words.as_str().into())).is_ok())
        });
        cx.spawn(async move |this, cx| {
            let done = put.await;
            let _ = this.update(cx, |s, cx| {
                if !done {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                if let Some(scan) = s.scan_mut(id) {
                    scan.told = Some((to, Act::done()));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// How long ago it was shared.
fn shared_ago(scan: &Scan, now: i64) -> Option<String> {
    let link = scan.link.as_ref()?;
    Some(exactly(now - link.at))
}

/// The pictures of the ships in it are asked for as long as the window is
/// open.
pub(super) fn open_pictures(shared: &Shared, cx: &mut Context<ScannerView>) {
    (shared.pilots).update(cx, |p, cx| p.open(Viewer::Scanner, cx));
    let pilots = shared.pilots.clone();
    cx.on_release(move |_, cx| pilots.update(cx, |p, _| p.close(Viewer::Scanner)))
        .detach();
}

impl ScannerView {
    /// `narrow`: the buttons are under the words.
    pub(super) fn held(
        &self,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let t = tokens(window, cx);
        let state = self.state.read(cx);
        let scan = state.scan().filter(|_| !state.options)?;
        let held = scan.held.as_ref()?;
        let (now, red) = (pilots::now(), color(t.alarm));
        let is_live = held.is_live(now);
        let holder = held.holder();

        let strong = |id: &'static str, name: &str| {
            div()
                .min_w_0()
                .text_color(color(t.text_strong))
                .child(Truncated::new(id, name.to_string()))
        };
        let ship = |ship: Option<&Ship>| {
            let name = ship.map(|s| s.name.clone());
            name.map(|name| div().flex_none().child(name))
        };
        let of = |id: Option<&Ship>| {
            let ink = color(t.text_secondary);
            id.map(|s| {
                picture(
                    self.ship(s.id, window, cx),
                    size::ROW_PICTURE,
                    icons::ITEM,
                    ink,
                )
            })
        };
        let more = (held.more() > 0).then(|| format!("+{} more", held.more()));
        let place = held
            .system()
            .map(str::to_string)
            .into_iter()
            .chain([held.when(now)]);
        let place = place.map(|part| format!("· {part}")).collect::<Vec<_>>();
        let who = div()
            .flex()
            .items_center()
            .gap(size::S8)
            .min_h(size::TABLE_ROW)
            // Rather another line than a name that's cut off.
            .when(narrow, |d| d.flex_wrap())
            .text_color(color(t.text))
            .children(of(held.ship()))
            .child(strong("held-pilot", held.pilot()))
            .children(ship(held.ship()))
            .child(match is_live {
                true => (div().flex_none())
                    .text_color(color(t.text_strong))
                    .font_weight(FontWeight::BOLD)
                    .child("held by"),
                false => div().flex_none().child("scrambled by"),
            })
            .children(of(holder.ship.as_ref()))
            .child(strong("held-by", &holder.name))
            .children(ship(holder.ship.as_ref()))
            .children(more.map(|more| div().flex_none().child(more)))
            .child(div().flex_none().child(place.join(" ")));

        let in_text = state.shared.tackled.read(cx).has_link(cx);
        let words = |words: SharedString| div().min_w_0().child(words);
        let below = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(size::S4)
            .text_size(text::DETAIL)
            .text_color(color(t.text));
        let below = match (held.got_away(), &scan.link) {
            (Some(away), _) => below.child(words(away.into())),
            (_, Some(link)) => {
                let ago = shared_ago(scan, now).unwrap_or_default();
                let short = link.url.trim_start_matches("https://").to_string();
                let rest = match in_text {
                    true => format!("from {ago} ago is in the Discord text."),
                    false => format!("was made {ago} ago."),
                };
                below
                    .child(
                        icons::dscan_link()
                            .size(size::ICON)
                            .text_color(color(t.text)),
                    )
                    .child(
                        Link::new("held-link", link.url.clone())
                            .label(short)
                            .ink(color(t.text_strong)),
                    )
                    .child(words(rest.into()))
            }
            (_, None) if !is_live => below.child(words(
                "EVE's log doesn't say when it ends, so neither does this.".into(),
            )),
            _ => {
                let sharer = self.state.clone();
                let share = move |cx: &mut gpui::App| sharer.update(cx, |s, cx| s.share(cx));
                let rest = match in_text {
                    true => "to put it in the Discord text.",
                    false => "to paste in a chat.",
                };
                let is_busy = scan.sharing.says_busy();
                // As the button of the window's that does the same.
                let label = match is_busy {
                    true => "Generating…",
                    false => super::view::DSCAN_LINK,
                };
                let is_making = state.says_making();
                let link = Link::to("held-share", label, share)
                    .disabled(is_making)
                    .when(is_busy, |l| l.ink(color(t.text)))
                    .when(!is_making, |l| l.ink(color(t.text_strong)))
                    .tip(
                        "Puts the whole scan on dscan.info and copies the link. \
                         Anyone with the link can see it.",
                    );
                below
                    .child(words(held.copied().into()))
                    .child(link)
                    .child(words(rest.into()))
            }
        };

        let copy = |id: &'static str, label: &'static str, to: To| {
            let told = scan.told.filter(|(which, _)| *which == to);
            let act = told.map(|(_, act)| act).unwrap_or_default();
            let state = self.state.clone();
            Button::new(id, label)
                .icon(icons::COPY)
                .act(act, "Copying…", "Copied")
                .on_click(move |_, _, cx| state.update(cx, |s, cx| s.copy_held(to, cx)))
        };
        let buttons = div().flex_none().child(
            ButtonRow::new()
                .button(copy("held-fleet", "Copy for Fleet", To::Fleet))
                .button(copy("held-discord", "Copy for Discord", To::Discord)),
        );
        let state = self.state.clone();
        let close = Button::icon_only("held-close", icons::CLOSE, "Dismiss")
            .bare()
            .on_click(move |_, _, cx| state.update(cx, Scanner::close_held));
        let tag = div()
            .flex()
            .flex_none()
            .items_center()
            .px(size::S12)
            .bg(red)
            .text_color(color(t.map_background))
            .font_weight(FontWeight::BOLD)
            .child("TACKLED");
        let edge = div().flex_none().w(size::HELD_EDGE).bg(red.opacity(QUIET));
        let body = div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap(size::S12)
            .px(size::S12)
            .py(size::S8)
            .when(narrow, |d| d.flex_col().gap(size::S8))
            .when(!narrow, |d| d.items_center())
            .child(
                div()
                    .min_w_0()
                    .when(!narrow, |d| d.flex_1())
                    .child(who)
                    .child(below),
            )
            .child(buttons);
        let ground = linear_gradient(
            90.,
            linear_color_stop(color(t.alarmed(HELD_LINE.0)), 0.),
            linear_color_stop(color(t.alarmed(HELD_LINE.1)), 1.),
        );
        let border = match is_live {
            true => red.opacity(EDGE),
            false => color(t.divider),
        };
        let line = div()
            .flex()
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(border)
            .when(is_live, |d| d.bg(ground))
            .child(if is_live { tag } else { edge })
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .pr(size::S8)
                    .child(close),
            );
        Some(line.into_any_element())
    }

    fn ship(
        &self,
        id: u32,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<std::sync::Arc<gpui::RenderImage>> {
        let known = self.state.read(cx).shared.pilots.read(cx);
        match known.drawn(Picture::Render(id), side(window)) {
            Drawn::There(drawn) => Some(drawn),
            Drawn::Nothing | Drawn::Waiting => None,
        }
    }

    /// Ask for the pictures that aren't there yet.
    pub(super) fn ask_ships(&self, window: &Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let held = state.scan().and_then(|s| s.held.as_ref());
        let ships = held.map(|h| h.ship().into_iter().chain(&h.holder().ship));
        let wanted = ships.into_iter().flatten();
        let wanted = wanted.map(|s| (Picture::Render(s.id), side(window)));
        let pilots = state.shared.pilots.clone();
        let missing = (pilots.read(cx)).missing_pictures(Viewer::Scanner, wanted.collect());
        if let Some(missing) = missing {
            cx.defer(move |cx| pilots.update(cx, |p, cx| p.want(Viewer::Scanner, missing, cx)));
        }
    }
}

fn side(window: &Window) -> u32 {
    (f32::from(size::ROW_PICTURE) * window.scale_factor()).round() as u32
}
