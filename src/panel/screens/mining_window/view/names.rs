//! What the sessions' tabs are called: ours, from what's known of the site,
//! or the player's own, typed in the tab's place.

use gpui::{
    div, prelude::*, AnyElement, App, ClipboardItem, Context, Entity, Focusable as _, Pixels,
    Point, Subscription, Window,
};
use gpui_component::input::Escape;

use super::MiningWindowView;
use crate::eve_data::universe;
use crate::mining::sessions::{could_be, Tab};
use crate::panel::kit::{
    icons, search, set_text, InputEvent, InputState, MenuItem, TabName, TextInput,
};
use crate::panel::mining::FULL;
use crate::panel::theme::size;
use crate::panel_bridge::{self, UiRequest};

pub struct Renaming {
    id: u64,
    field: Entity<InputState>,
    /// What was in it at first: if that's still there, nothing was typed.
    was: String,
    _typed: Subscription,
}

/// The tab before them all.
pub fn of_sites() -> TabName {
    TabName {
        icon: None,
        text: "Sites".into(),
        cut: None,
        tip: "".into(),
    }
}

pub fn on_tab(tab: &Tab) -> TabName {
    let title = tab.title.text.clone();
    let mut tip = title.clone();
    if tab.id == FULL {
        tip += "\nFrom the map";
    }
    if tab.is_named {
        tip += &format!("\n{}", tab.usual);
    }
    if let Some(began) = tab.began.as_ref().filter(|b| !tip.ends_with(*b)) {
        tip += &format!("\nSince {began}, EVE time");
    }
    TabName {
        icon: (tab.id == FULL).then_some(icons::MAP),
        text: title.into(),
        cut: tab.title.cut.clone(),
        tip: tip.into(),
    }
}

impl MiningWindowView {
    pub(super) fn renaming_field(&self, cx: &mut Context<Self>) -> Option<(usize, AnyElement)> {
        let renaming = self.renaming.as_ref()?;
        let at = self.shown.tabs.iter().position(|t| t.id == renaming.id)?;
        let field = TextInput::new(&renaming.field).accessibility_label("Name of the session");
        let field = div()
            .id("rename")
            .flex_none()
            .w(size::TAB_FIELD)
            .max_w_full()
            // Before the field, which would leave it with what's typed.
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.renaming = None;
                window.blur(cx);
                cx.notify();
            }))
            .child(field);
        Some((at, field.into_any_element()))
    }

    pub(super) fn rename(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.shown.tabs.get(tab).filter(|tab| tab.id != FULL) else {
            return;
        };
        let (id, was) = (tab.id, tab.title.text.clone());
        let field = cx.new(|cx| InputState::new(window, cx));
        set_text(&field, &was, window, cx);
        let typed = cx.subscribe(&field, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                this.keep_name(cx);
            }
        });
        let all = 0..was.len();
        let focus = field.clone();
        // Once the press that opened it is over, which takes the focus.
        window.defer(cx, move |window, cx| {
            focus.update(cx, |state, cx| state.set_selected_range(all, cx));
            window.focus(&focus.read(cx).focus_handle(cx), cx);
        });
        self.renaming = Some(Renaming {
            id,
            field,
            was,
            _typed: typed,
        });
        cx.notify();
    }

    fn keep_name(&mut self, cx: &mut Context<Self>) {
        let Some(Renaming { id, field, was, .. }) = self.renaming.take() else {
            return;
        };
        let name = field.read(cx).value().to_string();
        if name != was {
            (self.shared.mining).update(cx, |m, cx| m.rename_session(id, &name, cx));
        }
        cx.notify();
    }

    /// To keep what a session's scan had for all sites like it, of a name to
    /// choose if nobody told.
    fn full_item(&self, id: u64, cx: &App) -> Option<MenuItem> {
        const LABEL: &str = "Use as Full Site";
        let mining = &self.shared.mining;
        let (fresh, _) = mining.read(cx).teaches(id)?;
        let item = |label: &'static str, kind: Option<String>| {
            let mining = mining.clone();
            MenuItem::new(label, move |_, cx| {
                mining.update(cx, |m, cx| m.use_as_full(id, kind.clone(), cx));
            })
        };
        if fresh.site.is_some() {
            return Some(item(LABEL, None));
        }
        let ores: Vec<u32> = fresh.scan.survey.ores.keys().copied().collect();
        let names = could_be(&ores).into_iter();
        let names = names.map(|name| item(name, Some(name.to_string())));
        let names: Vec<_> = names.collect();
        let long = search::is_long(names.len());
        Some(MenuItem::submenu(LABEL, names).filtered(long))
    }

    pub(super) fn open_menu(
        &mut self,
        tab: usize,
        at: Point<Pixels>,
        by_key: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let i = tab;
        let Some(tab) = self.shown.tabs.get(tab) else {
            return;
        };
        let (id, name) = (tab.id, tab.title.text.clone());
        let (view, ours, close) = (
            cx.weak_entity(),
            self.shared.mining.clone(),
            self.shared.mining.clone(),
        );
        let rename = MenuItem::new("Rename", move |window, cx| {
            let _ = view.update(cx, |v, cx| v.rename(i, window, cx));
        });
        let mut names = Vec::new();
        if id != FULL {
            names.push(rename.icon(icons::EDIT));
        }
        if tab.is_named {
            names.push(MenuItem::new("Use Site's Name", move |_, cx| {
                ours.update(cx, |m, cx| m.rename_session(id, "", cx));
            }));
        }
        let copy = MenuItem::new("Copy Name", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
        });
        names.push(copy.icon(icons::COPY));
        let systems = &universe().systems;
        let place = tab.place.filter(|place| {
            let at = systems.binary_search_by_key(place, |s| s.id);
            at.is_ok_and(|i| systems[i].map.is_some())
        });
        let map = place.map(|place| {
            let show = move |_: &mut Window, _: &mut gpui::App| {
                panel_bridge::request(UiRequest::ShowOnMap(Some(place)));
            };
            vec![MenuItem::new("Show on Map", show).icon(icons::MAP)]
        });
        let label = match id {
            FULL => "Close Tab",
            _ => "Close Session",
        };
        let close = MenuItem::new(label, move |_, cx| {
            close.update(cx, |m, cx| m.close_sessions(&[id], cx));
        });
        let mut groups = vec![names];
        groups.extend(map);
        groups.extend(self.full_item(id, cx).map(|item| vec![item]));
        groups.push(vec![close.icon(icons::REMOVE)]);
        (self.menu).update(cx, |menu, cx| menu.open(groups, at, by_key, window, cx));
    }
}
