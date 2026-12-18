//! Intel Alerts, in its own window: the user's rules, "when this happens,
//! do that". They work with every window closed.
//!
//! [`Alerts`] (the state) gives what's new, from `shared.intel` and from
//! `crate::alerts::watch`, to the engine, and does what the engine says.
//! `view` lists the rules, `editor` is the form for one, and `draft` what
//! the form holds, without widgets.

mod draft;
mod editor;
mod popup;
mod view;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt as _;
use gpui::{App, AppContext as _, Context, Entity, Task, Window};
use gpui_kit_assets::IconName;

use self::draft::Draft;
use self::popup::Popups;
use super::{Screen, Shared};
use crate::alerts::engine::{Alert, Engine};
use crate::alerts::rules::{PopupSettings, Rule, Sound, When};
use crate::alerts::sound;
use crate::alerts::watch::{self, Wanted};
use crate::eve_api::Api;
use crate::intel::positions::now;
use crate::panel::intel::{Intel, News};
use crate::panel::kit::icons;
pub use view::AlertsView;

/// How often to see whether a fight is over, while one is waited for.
const TICK: Duration = Duration::from_secs(1);
/// The corporations of the game itself, where anybody can be: not a side.
const NPC_CORPORATIONS: std::ops::Range<u64> = 1_000_000..2_000_000;

pub struct Alerts {
    shared: Shared,
    engine: Engine,
    popups: Entity<Popups>,
    /// What the follower reads.
    wanted: Arc<Mutex<Wanted>>,
    /// The characters whose sides were asked for.
    asked: HashSet<String>,
    page: Page,
    /// The last rule removed, and its place, to put it back.
    removed: Option<(usize, Rule)>,
    drafts: usize,
    /// Waits for the end of a fight.
    tick: Option<Task<()>>,
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Rules,
    /// What to start a new rule from.
    New,
    Edit(Box<Draft>),
}

impl Screen for Alerts {
    const TITLE: &'static str = "Alerts";
    const ICON: IconName = icons::ALERTS;
    const DEFAULT_SIZE: (u32, u32) = (760, 720);
    type View = AlertsView;

    fn new(shared: &Shared, cx: &mut Context<Self>) -> Self {
        let mut alerts = Alerts {
            shared: shared.clone(),
            engine: Engine::new(now()),
            popups: cx.new(|cx| Popups::new(shared, cx)),
            wanted: Arc::default(),
            asked: HashSet::new(),
            page: Page::Rules,
            removed: None,
            drafts: 0,
            tick: None,
        };
        // Alone in its process, a feature leaves the alerts to the panel.
        if !shared.status.read(cx).one_window {
            alerts.watch(cx);
        }
        alerts
    }

    fn view(
        state: Entity<Self>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<AlertsView>,
    ) -> AlertsView {
        AlertsView::new(state, shared, window, cx)
    }
}

impl Alerts {
    fn watch(&mut self, cx: &mut Context<Self>) {
        self.config_changed(cx);
        cx.observe(&self.shared.store, |this, _, cx| this.config_changed(cx))
            .detach();
        cx.subscribe(&self.shared.intel, Self::intel_came).detach();
        let mut news = watch::start(Arc::clone(&self.wanted));
        cx.spawn(async move |this, cx| {
            while let Some(news) = news.next().await {
                if this.update(cx, |s, cx| s.came(news, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn config_changed(&mut self, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        self.engine.set_rules(&config.alerts);
        let wanted = Wanted::by(&config.alerts, config.eve_settings_dir.clone());
        if let Ok(mut now) = self.wanted.lock() {
            if *now != wanted {
                *now = wanted;
            }
        }
        self.find_mine(cx);
    }

    /// Who my characters are, and who they fly for.
    fn find_mine(&mut self, cx: &mut Context<Self>) {
        let config = self.shared.config(cx);
        // Their kills aren't news. Nobody's asked about without a rule.
        let kills = |r: &Rule| matches!(&r.when, When::Intel(i) if i.kills);
        let ask = config.intel.kills && config.alerts.active().any(kills);
        let listed = config.characters.iter().chain(&config.main_character);
        let mut names: HashSet<String> = listed.cloned().collect();
        let accounts = self.shared.accounts(cx).unwrap_or_default();
        names.extend(accounts.list.into_iter().flat_map(|a| a.characters));
        let positions = self.shared.intel.read(cx).positions.clone();
        names.extend(positions.iter().map(|(name, _)| name.clone()));
        self.engine.mine.names.clone_from(&names);
        if !ask || names.is_empty() || names == self.asked {
            return;
        }
        self.asked.clone_from(&names);
        let sides = cx.background_spawn(async move {
            let names: Vec<String> = names.into_iter().collect();
            let pilots = Api::shared().pilots(&names);
            let ids: Vec<u64> = pilots.into_values().flatten().map(|p| p.id).collect();
            let sides = Api::shared().affiliations(&ids).into_values();
            let side = |a: crate::eve_api::Affiliation| a.alliance.unwrap_or(a.corporation);
            sides
                .map(side)
                .filter(|s| !NPC_CORPORATIONS.contains(s))
                .collect::<HashSet<u64>>()
        });
        cx.spawn(async move |this, cx| {
            let sides = sides.await;
            let _ = this.update(cx, |s, _| s.engine.mine.sides = sides);
        })
        .detach();
    }

    fn intel_came(&mut self, intel: Entity<Intel>, news: &News, cx: &mut Context<Self>) {
        let positions = intel.read(cx).positions.clone();
        self.engine.positions.clone_from(&positions);
        let now = now();
        for heard in &news.heard {
            if let Some(alert) = self.engine.heard(heard, now) {
                intel.update(cx, |intel, cx| intel.mark_alerted(heard, cx));
                self.alert(&alert, cx);
            }
        }
        for kill in &news.kills {
            if let Some(alert) = self.engine.killed(kill, now) {
                self.alert(&alert, cx);
            }
        }
    }

    /// Something happened in the game, or was said.
    fn came(&mut self, news: Vec<watch::News>, cx: &mut Context<Self>) {
        let now = now();
        for new in news {
            let alert = match new {
                watch::News::Happened(happened) => self.engine.happened(&happened, now),
                watch::News::Said(message) => self.engine.said(&message, now),
            };
            if let Some(alert) = alert {
                self.alert(&alert, cx);
            }
        }
        if self.engine.is_waiting() && self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(TICK).await;
                let waiting = this.update(cx, |s, cx| {
                    for alert in s.engine.tick(crate::intel::positions::now()) {
                        s.alert(&alert, cx);
                    }
                    if !s.engine.is_waiting() {
                        s.tick = None;
                    }
                    s.tick.is_some()
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }));
        }
    }

    fn alert(&mut self, alert: &Alert, cx: &mut Context<Self>) {
        let popup = alert.popup && Popups::supported(cx);
        if popup {
            self.popups.update(cx, |p, cx| p.show(alert, cx));
        }
        if alert.desktop || (alert.popup && !popup) {
            popup::send_to_desktop(alert);
        }
        if let Some(sound) = &alert.sound {
            self.play(sound, cx);
        }
    }

    fn play(&self, sound: &Sound, cx: &App) {
        sound::play(sound, self.shared.config(cx).alerts.volume);
    }

    /// Do what `rule` does, as if it had happened.
    fn try_rule(&mut self, rule: &Rule, cx: &mut Context<Self>) {
        let alert = Alert {
            title: "Alerts look like this".into(),
            lines: vec![rule.when.sentence()],
            popup: rule.popup,
            desktop: rule.desktop,
            sound: rule.sound.clone(),
        };
        self.alert(&alert, cx);
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    /// Open the form: for `rule` itself, or to make a new one from it.
    fn open(&mut self, rule: Rule, is_new: bool, cx: &mut Context<Self>) {
        self.drafts += 1;
        let original = (!is_new).then(|| rule.clone());
        let draft = Draft::of(self.drafts, rule, original);
        self.show(Page::Edit(Box::new(draft)), cx);
    }

    /// Change the rule in the form.
    fn change(&mut self, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        if let Page::Edit(draft) = &mut self.page {
            let before = draft.clone();
            change(draft);
            if *draft != before {
                cx.notify();
            }
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Page::Edit(draft) = &self.page else {
            return;
        };
        if draft.problem().is_some() {
            return;
        }
        let (original, rule) = (draft.original.clone(), draft.rule());
        self.shared.edit(cx, move |c| {
            draft::keep(&mut c.alerts, original.as_ref(), &rule);
        });
        self.removed = None;
        self.show(Page::Rules, cx);
    }

    fn remove(&mut self, rule: Rule, cx: &mut Context<Self>) {
        let rules = &self.shared.config(cx).alerts.rules;
        let Some(index) = rules.iter().position(|r| r.same(&rule)) else {
            return;
        };
        self.removed = Some((index, rule.clone()));
        self.shared
            .edit(cx, move |c| draft::remove(&mut c.alerts, &rule));
        cx.notify();
    }

    fn undo_remove(&mut self, cx: &mut Context<Self>) {
        if let Some((index, rule)) = self.removed.take() {
            self.shared
                .edit(cx, move |c| draft::put_back(&mut c.alerts, index, &rule));
            cx.notify();
        }
    }

    fn switch(&mut self, rule: Rule, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| draft::switch(&mut c.alerts, &rule, on));
    }

    fn switch_group(&mut self, group: String, on: bool, cx: &mut Context<Self>) {
        self.shared
            .edit(cx, move |c| draft::switch_group(&mut c.alerts, &group, on));
    }

    fn set_popup(
        &mut self,
        set: impl Fn(&mut PopupSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.shared.edit(cx, move |c| set(&mut c.alerts.popup));
    }

    /// One to see where they are.
    fn show_sample(&mut self, cx: &mut Context<Self>) {
        let alert = Alert {
            title: "Alerts show here".into(),
            lines: vec!["Click one to dismiss it.".into()],
            popup: true,
            desktop: false,
            sound: None,
        };
        self.alert(&alert, cx);
    }

    fn set_volume(&mut self, volume: u8, cx: &mut Context<Self>) {
        self.shared.edit(cx, move |c| c.alerts.volume = volume);
    }
}
