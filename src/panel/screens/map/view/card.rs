//! The details of the system picked: its intel, what's known of it, and
//! where to go from it.

use std::rc::Rc;

use gpui::{div, prelude::*, Context, Div, Window};
use gpui_component::scroll::ScrollableElement as _;

use super::{glow, MapView};
use crate::clock::ago;
use crate::intel::popup::{Most, Popup};
use crate::intel::positions::now;
use crate::map::chart::Kind;
use crate::map::colors::{age_color, rounded_security, security_color, Mode};
use crate::map::mining;
use crate::mining::book::{Now, Site, Source};
use crate::mining::time::span;
use crate::panel::kit::{column, frame, icons, Button, ButtonRow, HelpIcon, Truncated};
use crate::panel::screens::intel_card;
use crate::panel::screens::map::{Map, Tab};
use crate::panel::theme::{color, size, text};
use crate::panel::tokens::{Rgb, Tokens};
use crate::panel_bridge::{self, UiRequest};

/// The most sites to mine in the details: a website could list any number.
const SITES: usize = 40;
const IN_CARD: Most = Most {
    pilots: 20,
    ships: 10,
    lost: 5,
};

/// For what starts with a small letter after a site's name on the map, and
/// is alone here.
fn capital(said: &str) -> String {
    let mut chars = said.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

impl MapView {
    /// All the intel of the system picked.
    pub(super) fn details(&self, cx: &gpui::App) -> Option<(usize, Rc<Popup>)> {
        let map = self.state.read(cx);
        let picked = map.picked?;
        let found = map.known.get(&picked).filter(|f| !f.is_empty())?;
        let held = self.over_rows || self.row.is_some();
        let before = self.details.as_ref().filter(|(s, _)| held && *s == picked);
        Some(before.cloned().unwrap_or_else(|| {
            let known = map.shared.pilots.read(cx);
            let stats = |id| known.stats(id);
            let types = crate::eve_data::types();
            let who = map.shared.standings.read(cx).known();
            let popup = Popup::new(found, IN_CARD, types, &who, stats);
            (picked, Rc::new(popup))
        }))
    }

    /// The same, drawn.
    fn heard(
        &mut self,
        system: usize,
        details: &Popup,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let (head, rows, row) = self.state.update(cx, |map, cx| {
            map.with_look(t, true, cx, |look, cx| {
                // As it is now, also while the rows are kept in their places.
                let (count, said, ink) = match map.intel.get(&system) {
                    Some(intel) if !intel.clear => {
                        let when = ago(look.now - intel.time);
                        let count = intel_card::count(intel.crowd, t).map(|c| c.into_any_element());
                        let count = count.unwrap_or_else(|| "Intel".into_any_element());
                        let ink = match intel.only_friends {
                            true => t.friend,
                            false => Rgb(age_color(intel.age(look.now))),
                        };
                        (Some(count), format!(", {when} ago"), ink)
                    }
                    other => {
                        let time = other.map_or(details.time, |i| i.time);
                        let when = ago(look.now - time);
                        (None, format!("Reported clear {when} ago"), t.positive)
                    }
                };
                let friends = map.intel.get(&system).filter(|i| !i.clear);
                let friends = friends.and_then(|i| intel_card::friendly(i.crowd, t));
                let fresh = (map.intel.get(&system)).is_some_and(|i| i.is_fresh(look.now));
                let worst = intel_card::worst(&details.pilots, look).filter(|_| map.settings.tags);
                let head = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(size::S8)
                    .px(size::S12)
                    .text_size(text::BODY)
                    .child(glow(color(ink), fresh))
                    .child(div().flex().children(count).child(said))
                    .children(worst)
                    .children(
                        intel_card::which_alerts(&map.alerts_of(system, cx))
                            .map(|which| HelpIcon::new("alerted", which).icon(icons::ALERTS)),
                    )
                    // Last: they may come later, and nothing moves.
                    .children(friends.map(|f| f.ml_auto()));
                let (rows, row) = intel_card::rows(details, system, look, window, cx);
                (head, rows, row)
            })
        });
        if let Some(row) = row.filter(|_| row != self.row) {
            self.rows.scroll_to_item(row);
        }
        self.row = row;
        // Only these scroll: what's around them is always there.
        let rows = div()
            .id("details-rows")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.rows)
            .on_hover(cx.listener(|view, over: &bool, _, cx| {
                view.over_rows = *over;
                cx.notify();
            }))
            .children(rows);
        let rows = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(rows)
            .vertical_scrollbar(&self.rows);
        (head, rows)
    }

    /// What's known of the system picked, and where to go from it.
    pub(super) fn card(
        &mut self,
        details: Option<&Popup>,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let picked = self.state.read(cx).picked?;
        if self.sites_of.replace(picked) != Some(picked) {
            self.sites_scroll.set_offset(gpui::Point::default());
        }
        let heard = details.map(|details| self.heard(picked, details, t, window, cx));
        let (heard, rows) = heard.unzip();
        let map = self.state.read(cx);
        let s = &map.data.systems[picked];
        let region = map.data.region(s.region).map_or("", |r| r.name.as_str());
        let security = rounded_security(s.security);
        let fact = |label: &'static str, value: String| {
            div()
                .flex()
                .justify_between()
                .gap(size::S8)
                .child(
                    div()
                        .flex_none()
                        .text_color(color(t.text_secondary))
                        .child(label),
                )
                .child(div().min_w_0().child(Truncated::new(label, value)))
        };
        let mut facts = Vec::new();
        if let Some(away) = map.shared.intel.read(cx).jumps.get(&picked) {
            facts.push(fact("Jumps Away", away.to_string()));
        }
        if let Some(home) = map.home.filter(|&h| h != picked && map.is_on_map(h)) {
            let far = map.data.systems[home].light_years(s);
            facts.push(fact("Distance", format!("{far:.2} ly")));
        }
        if let Some(activity) = &map.status.activity {
            let a = activity.get(&picked).copied().unwrap_or_default();
            facts.push(fact("Jumps, Last Hour", a.jumps.to_string()));
            facts.push(fact("Ships Destroyed", a.ships.to_string()));
            facts.push(fact("Pods Destroyed", a.pods.to_string()));
            facts.push(fact("NPC Kills", a.npc_kills.to_string()));
        }
        if let Some(holder) = map.status.holders.as_ref().and_then(|h| h.get(&picked)) {
            if let Some(name) = map.status.names.get(holder) {
                facts.push(fact("Held By", name.clone()));
            }
        }
        let sites = map.sites.get(&picked).filter(|_| map.mode == Mode::Mining);
        let sited = sites.is_some();
        let sites = sites.map(|sites| self.sites(sites, t, window, cx));
        let go = |f: fn(&mut Map, usize, &mut Context<Map>)| {
            let state = self.state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                state.update(cx, |map, cx| f(map, picked, cx))
            }
        };
        let mut buttons = ButtonRow::new();
        if map.tab != Tab::Region(s.region) {
            buttons = buttons.button(Button::new("region", "Region").on_click(go(
                |map, system, cx| {
                    let region = map.region_of(system);
                    map.open(Tab::Region(region), cx);
                    map.show(system, cx);
                },
            )));
        }
        if map.chart.kind
            != (Kind::Nearby {
                centre: picked,
                jumps: map.settings.nearby_jumps,
            })
        {
            buttons = buttons.button(Button::new("nearby", "Nearby").on_click(go(
                |map, system, cx| {
                    map.open(Tab::Nearby, cx);
                    map.set_around(Some(system), cx);
                },
            )));
        }
        buttons = buttons.button(Button::new("range", "Jump Range").on_click(go(
            |map, system, cx| {
                map.set_from(Some(system), cx);
                map.set_mode(Mode::JumpRange, cx);
            },
        )));
        // Alone in its process, the map has no alerts.
        let alone = map.shared.status.read(cx).one_window;
        let system_id = s.id;
        let notify = (!alone).then(|| {
            Button::new("notify", "New Alert")
                .icon(icons::ALERTS)
                .tip("Start an alert for hostiles reported in this system")
                .on_click(move |_, _, _| {
                    panel_bridge::request(UiRequest::NewAlertFor(system_id));
                })
        });
        let card = column(size::S8)
            // As tall as there's room for.
            .min_h_0()
            .w(size::MAP_CARD)
            .py(size::S12)
            .track_focus(&self.card_focus)
            .occlude()
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_field))
            .text_size(text::DETAIL)
            .text_color(color(t.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(size::S8)
                    .px(size::S12)
                    .text_size(text::BODY)
                    .child(div().text_color(color(t.text_strong)).child(s.name.clone()))
                    .child(
                        div()
                            .text_color(color(Rgb(security_color(s.security))))
                            .child(format!("{security:.1}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(color(t.text_secondary))
                            .child(Truncated::new("card-region", region.to_string())),
                    )
                    .child(
                        Button::icon_only("unpick", icons::REMOVE, "Close Details")
                            .on_click(cx.listener(|view, _, window, cx| view.unpick(window, cx))),
                    ),
            )
            .children(heard)
            .children(rows)
            .children(sites)
            .child(
                column(size::S2)
                    .flex_none()
                    .px(size::S12)
                    .when(sited, |d| d.pt(size::S8))
                    .children(facts),
            )
            .child(
                column(size::S8)
                    .flex_none()
                    .px(size::S12)
                    .child(buttons)
                    .children(notify.map(|b| ButtonRow::new().button(b))),
            );
        Some(card)
    }

    /// All the sites of a system, with who told of each and when.
    fn sites(
        &self,
        sites: &[Site],
        t: &Tokens,
        window: &Window,
        cx: &gpui::App,
    ) -> impl IntoElement {
        let map = self.state.read(cx);
        let sources = &map.shared.config(cx).mining.sources;
        let now = now();
        let said = |site: &Site| {
            let who = match &site.source {
                Source::Scan => "Probe Scanner",
                Source::Hub => "Sovereignty hub",
                Source::Copied => "Copied table",
                Source::Set(id) => (sources.iter().find(|s| s.id == *id))
                    .map_or("A website", |source| source.name.as_str()),
            };
            let takes = site
                .respawn
                .map(|secs| format!(", returns after {}", span(secs)));
            let when = ago(now - site.heard);
            format!("{who}, {when} ago{}", takes.unwrap_or_default())
        };
        let more = sites.len().saturating_sub(SITES);
        let more = (more > 0).then(|| {
            let said = div().text_color(color(t.text_secondary));
            said.child(format!("+{more} more"))
        });
        let rows = sites.iter().take(SITES).enumerate().map(|(i, site)| {
            let ink = match site.now {
                Now::Mined(_) => t.text_secondary,
                _ => t.text,
            };
            let state = capital(&mining::state(site, now));
            column(size::S2)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(size::S8)
                        .child(
                            div()
                                .min_w_0()
                                .text_color(color(t.text_strong))
                                .child(Truncated::new(("site", i), site.name.clone())),
                        )
                        .child(div().flex_none().text_color(color(ink)).child(state)),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_color(color(t.text_secondary))
                        .child(Truncated::new(("site-source", i), said(site))),
                )
        });
        let list = div()
            .id("sites")
            .track_focus(&self.sites_focus)
            .on_key_down({
                let scroll = self.sites_scroll.clone();
                move |ev: &gpui::KeyDownEvent, window, cx| {
                    let page = scroll.bounds().size.height;
                    let mut at = scroll.offset();
                    match ev.keystroke.key.as_str() {
                        _ if ev.keystroke.modifiers.modified() => return,
                        "down" => at.y -= size::FORM_ROW,
                        "up" => at.y += size::FORM_ROW,
                        "pagedown" => at.y -= page,
                        "pageup" => at.y += page,
                        _ => return,
                    }
                    let end = scroll.max_offset().y;
                    at.y = at.y.clamp(-end, gpui::Pixels::ZERO);
                    scroll.set_offset(at);
                    cx.stop_propagation();
                    window.refresh();
                }
            })
            .flex()
            .flex_col()
            .min_h_0()
            .gap(size::S8)
            .px(size::S12)
            .overflow_y_scroll()
            .track_scroll(&self.sites_scroll)
            .children(rows)
            .children(more);
        let ring = frame::shows_ring(&self.sites_focus, window);
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(size::PREVIEW_MAX)
            .child(list)
            .vertical_scrollbar(&self.sites_scroll)
            .when(ring, |d| d.child(frame::edge_ring(color(t.border_primary))))
    }
}
