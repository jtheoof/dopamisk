//! The drone groups of an account, with the drones of one of its ships in
//! them: drag drones from one to another, as with Move Drone in the game.
//!
//! What EVE lists of a character's assets has the drones, by the same IDs
//! as in the groups. The changes are to a copy of the account's groups, kept
//! until they're saved or discarded.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyElement, Focusable as _, Task};
use gpui_component::Icon;

use super::files::Owner;
use super::*;
use crate::assets::load::{self, Disk, Esi, Holding, Kept};
use crate::assets::tree::Tree;
use crate::eve_login::{Known, Login, Problem};
use crate::eve_settings::drones::{self, Account, Group, Use};
use crate::eve_settings::edit;
use crate::intel::positions::now;
use crate::panel::kit::{
    commit_typing, picture, set_text, Choice, Choices, Dropdown, InputEvent, InputState, TextInput,
    Truncated,
};
use crate::panel::pilots::{Drawn, Viewer};
use crate::panel::theme::font;
use crate::panel::tokens::Tokens;
use crate::pilots::pictures::Picture;

/// How often it's looked whether EVE has a new list, and how old this is.
const TICK: Duration = Duration::from_secs(30);
/// Seconds before someone EVE didn't answer for is asked about again.
const AGAIN: i64 = 300;

/// A drone in a ship's bay, or a stack: EVE has one ID for all of it.
#[derive(Debug, Clone, PartialEq)]
struct Bay {
    id: u64,
    kind: u32,
    name: String,
    /// EVE's group of the type, which a drone group is of.
    category: u32,
    quantity: u64,
}

/// A ship with drones in it.
#[derive(Debug, Clone, PartialEq)]
struct Ship {
    id: u64,
    kind: u32,
    name: String,
    /// What it's called in the dropdown.
    label: String,
    bays: Vec<Bay>,
}

/// An account's groups in the file, and as they were changed here.
struct Draft {
    file: Account,
    now: Account,
}

/// What's dragged: some drones of a kind.
#[derive(Clone)]
struct Dragged {
    account: u64,
    drones: Vec<u64>,
    name: SharedString,
    category: u32,
    count: u64,
}

impl Dragged {
    fn label(&self) -> String {
        match self.count {
            1 => self.name.to_string(),
            n => format!("{} × {n}", self.name),
        }
    }
}

/// What's under the pointer meanwhile.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        div()
            .font_family(font(cx))
            .flex()
            .items_center()
            .gap(size::S8)
            .h(size::CONTROL)
            .px(size::S12)
            .bg(color(t.surface_popup))
            .border_1()
            .border_color(color(t.border_primary))
            .text_size(text::BODY)
            .text_color(color(t.text))
            .child(Icon::new(IconName::Drone).size(size::ICON))
            .child(self.0.clone())
    }
}

/// Where drones are dropped.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    NoGroup,
    Group(usize),
    New,
}

pub struct DroneGroups {
    files: Entity<Files>,
    shared: Shared,
    /// By account, or why it can't be read.
    drafts: BTreeMap<u64, Result<Draft, String>>,
    /// The [`Files::revision`] they were read at.
    read_at: Option<u64>,
    /// An account whose changes are being saved.
    saving: Option<u64>,
    kept: Kept,
    /// The ships with drones, by character.
    ships: HashMap<u64, Arc<Vec<Ship>>>,
    /// What's on disk was read.
    known: bool,
    asking: bool,
    /// EVE has nothing new before then, in Unix time.
    next: i64,
    logins: Known,
    /// The ship picked for each character.
    picked: HashMap<u64, u64>,
    ship: Choices<Choice<u64>>,
    new_name: Entity<InputState>,
    name: Entity<InputState>,
    /// The account and the group whose name is being typed.
    renaming: Option<(u64, usize)>,
    /// Whether there's room to say which group is the favorite.
    wide: bool,
    /// Why the last thing done here wasn't.
    problem: Option<String>,
    _ticking: Task<()>,
    _subs: Vec<Subscription>,
}

impl Page for DroneGroups {
    const TITLE: &'static str = "Drone Groups";
    const ORDER: u8 = 30;
    const WHO: Option<Who> = Some(Who::Character);

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let new_name = cx.new(|cx| InputState::new(window, cx));
        let name = cx.new(|cx| InputState::new(window, cx));
        let (ship, ship_sub) = Choices::searched(window, cx, |this: &mut Self, id, _, cx| {
            if let Some(character) = this.character(cx) {
                this.picked.insert(character, id);
            }
            cx.notify();
        });
        let _subs = vec![
            ship_sub,
            cx.observe(files, |this, _, cx| this.read(cx)),
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
            cx.observe(&shared.logins, |this, _, cx| this.logins_changed(cx)),
            cx.subscribe_in(
                &new_name,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => this.add_typed(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(&name, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Blur | InputEvent::PressEnter { .. } = ev {
                    this.renamed(cx);
                }
            }),
            cx.on_release(|this, cx| {
                let pilots = this.shared.pilots.clone();
                pilots.update(cx, |p, _| p.close(Viewer::Drones));
            }),
        ];
        shared.logins.update(cx, |l, cx| l.look(cx));
        // It ends with the page.
        let _ticking = cx.spawn(async move |this, cx| loop {
            let on = this.update(cx, |this, cx| {
                this.check(cx);
                cx.notify();
            });
            if on.is_err() {
                break;
            }
            cx.background_executor().timer(TICK).await;
        });
        let mut page = DroneGroups {
            files: files.clone(),
            shared: shared.clone(),
            drafts: BTreeMap::new(),
            read_at: None,
            saving: None,
            kept: Kept::default(),
            ships: HashMap::new(),
            known: false,
            asking: false,
            next: 0,
            logins: shared.logins.read(cx).known.clone(),
            picked: HashMap::new(),
            ship,
            new_name,
            name,
            renaming: None,
            wide: true,
            problem: None,
            _ticking,
            _subs,
        };
        page.read(cx);
        page
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let changed = self.changed(cx);
        let names: Vec<&str> = changed.iter().map(|(o, _)| &*o.name).collect();
        changes_on(changed.iter().map(|(_, n)| n).sum(), &names, "accounts")
    }

    fn saves(&self, cx: &App) -> Vec<Save> {
        let changed = self.changed(cx).into_iter();
        changed.filter_map(|(o, _)| self.to_save(o)).collect()
    }
}

/// What it knows.
impl DroneGroups {
    /// Read the accounts' groups, if the files may have changed since.
    fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let files = self.files.read(cx);
        let revision = files.revision;
        if self.read_at == Some(revision) || !files.loaded() {
            return;
        }
        self.read_at = Some(revision);
        let owners = files.owners(Who::Account).iter();
        let owners: Vec<_> = owners.map(|o| (o.id, o.file.clone())).collect();
        let task = cx.background_spawn(async move {
            let read = |(id, file): (u64, std::path::PathBuf)| {
                (id, edit::read(&file).map(|root| drones::read(&root)))
            };
            owners.into_iter().map(read).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let there = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.read_at == Some(revision) {
                    this.learn_groups(there, cx);
                }
            });
        })
        .detach();
    }

    fn learn_groups(&mut self, there: Vec<(u64, Result<Account, String>)>, cx: &mut Context<Self>) {
        let saved = matches!(self.files.read(cx).result, Some(Ok(_)));
        let saved = self.saving.take().filter(|_| saved);
        let mut old = std::mem::take(&mut self.drafts);
        for (id, file) in there {
            let file = match file {
                Ok(file) => file,
                Err(e) => {
                    self.drafts.insert(id, Err(e));
                    continue;
                }
            };
            let draft = match old.remove(&id) {
                // Nothing of it changed in the game: the changes stand.
                Some(Ok(draft)) if saved != Some(id) && draft.file == file => draft,
                Some(Ok(draft))
                    if saved != Some(id)
                        && draft.now != draft.file
                        // Else they were saved, with those of other pages.
                        && !draft.now.is_saved(&draft.file, &file) =>
                {
                    let say = "EVE saved other drone groups meanwhile: your changes are gone.";
                    self.problem = Some(say.into());
                    self.renaming = None;
                    Draft {
                        now: file.clone(),
                        file,
                    }
                }
                _ => Draft {
                    now: file.clone(),
                    file,
                },
            };
            self.drafts.insert(id, Ok(draft));
        }
        cx.notify();
    }

    fn logins_changed(&mut self, cx: &mut Context<Self>) {
        let logins = self.shared.logins.read(cx).known.clone();
        let same = logins.same_as(&self.logins);
        // Maybe in another order.
        self.logins = logins;
        if !same {
            self.next = 0;
            self.check(cx);
        }
        cx.notify();
    }

    /// Show what's kept of the assets, then ask EVE if there may be more.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.asking {
            return;
        }
        let logins = match &self.logins {
            Known::Read(logins) if self.known && now() >= self.next => Some(logins.clone()),
            _ if self.known => return,
            _ => None,
        };
        self.asking = true;
        let asked = logins.is_some();
        let task = cx.background_spawn(async move {
            let kept = match logins {
                Some(logins) => ask(&logins),
                None => Disk::shared().kept(),
            };
            let ships = ships(&kept);
            (kept, ships)
        });
        cx.spawn(async move |this, cx| {
            let (kept, ships) = task.await;
            let _ = this.update(cx, |this, cx| {
                let none = |(_, problem): &(String, Problem)| *problem == Problem::NoAnswer;
                if asked {
                    let until = kept.holdings.iter().map(|h| h.until).min();
                    this.next = match kept.troubles.iter().any(none) {
                        true => now() + AGAIN,
                        false => until.unwrap_or(i64::MAX).max(now() + TICK.as_secs() as i64),
                    };
                }
                (this.kept, this.ships) = (kept, ships);
                this.asking = false;
                let first = !std::mem::replace(&mut this.known, true);
                if first {
                    this.check(cx);
                }
                // EVE, or the keyring, may have said that a login is gone.
                if asked {
                    this.shared.logins.update(cx, |l, cx| l.sync(cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn character(&self, cx: &App) -> Option<u64> {
        self.files.read(cx).picked(Who::Character).map(|o| o.id)
    }

    /// The account of the character picked.
    fn account(&self, cx: &App) -> Option<u64> {
        self.files.read(cx).picked(Who::Character)?.account
    }

    /// The ship shown: the first until one is picked.
    fn shown(&self, cx: &App) -> Option<Ship> {
        let character = self.character(cx)?;
        let ships = self.ships.get(&character)?;
        let picked = self.picked.get(&character);
        let its = ships.iter().find(|s| Some(&s.id) == picked);
        its.or(ships.first()).cloned()
    }

    fn draft(&self, account: u64) -> Option<&Draft> {
        self.drafts.get(&account)?.as_ref().ok()
    }

    /// The accounts with changes to save, and how many.
    fn changed<'a>(&self, cx: &'a App) -> Vec<(&'a Owner, usize)> {
        let owners = self.files.read(cx).owners(Who::Account).iter();
        let changes = |o: &Owner| self.draft(o.id).map_or(0, |d| d.now.changes(&d.file));
        let all = owners.map(|o| (o, changes(o)));
        all.filter(|(_, n)| *n > 0).collect()
    }

    fn to_save(&self, account: &Owner) -> Option<Save> {
        let draft = self.draft(account.id)?;
        let (path, before, now) = (account.file.clone(), draft.file.clone(), draft.now.clone());
        Some(Save {
            reason: "drone groups",
            make: Box::new(move || {
                edit::stage(&[path], |_, root| drones::save(root, &before, &now))
            }),
        })
    }
}

/// What the player does.
impl DroneGroups {
    /// Change the groups of an account, and say why if it can't be.
    fn change<T>(
        &mut self,
        account: u64,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Account) -> Result<T, String>,
    ) -> Option<T> {
        cx.notify();
        // They'd be lost once what's being saved is read again.
        if self.saving.is_some() {
            return None;
        }
        let Some(Ok(draft)) = self.drafts.get_mut(&account) else {
            return None;
        };
        let done = f(&mut draft.now);
        self.problem = done.as_ref().err().cloned();
        done.ok()
    }

    fn dropped(&mut self, d: &Dragged, to: Target, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.new_name.read(cx).value().trim().to_string();
        let done = self.change(d.account, cx, |a| {
            let to = match to {
                Target::NoGroup => None,
                Target::Group(key) => Some(key),
                Target::New if typed.is_empty() => {
                    Some(a.add(&a.free_name(&drones::suggest(&d.name)))?)
                }
                Target::New => Some(a.add(&typed)?),
            };
            if a.put(&d.drones, d.category, to) {
                return Ok(());
            }
            let group = to.and_then(|key| a.group(key));
            let group = group.map(|g| g.name.clone()).unwrap_or_default();
            Err(format!(
                "{group} holds another kind of drones than {}.",
                d.name
            ))
        });
        if done.is_some() && to == Target::New {
            set_text(&self.new_name, "", window, cx);
        }
    }

    fn add_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.new_name.read(cx).value().to_string();
        let Some(account) = self.account(cx) else {
            return;
        };
        if self.change(account, cx, |a| a.add(&typed)).is_some() {
            set_text(&self.new_name, "", window, cx);
        }
    }

    fn rename(&mut self, account: u64, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.draft(account).and_then(|d| d.now.group(key));
        let Some(name) = group.map(|g| g.name.clone()) else {
            return;
        };
        set_text(&self.name, &name, window, cx);
        self.renaming = Some((account, key));
        let focus = self.name.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        cx.notify();
    }

    fn renamed(&mut self, cx: &mut Context<Self>) {
        let Some((account, key)) = self.renaming.take() else {
            return;
        };
        let name = self.name.read(cx).value().to_string();
        self.change(account, cx, |a| a.rename(key, &name));
    }

    fn discard(&mut self, account: u64, cx: &mut Context<Self>) {
        self.renaming = None;
        self.change(account, cx, |_| Ok(()));
        if let Some(Ok(draft)) = self.drafts.get_mut(&account) {
            draft.now = draft.file.clone();
        }
    }

    fn save(&mut self, account: u64, cx: &mut Context<Self>) {
        let files = self.files.read(cx);
        let owner = files.owners(Who::Account).iter().find(|o| o.id == account);
        let save = owner.and_then(|o| self.to_save(o));
        let Some(save) = save.filter(|_| files.can_write()) else {
            return;
        };
        self.saving = Some(account);
        self.problem = None;
        self.files.update(cx, |f, cx| {
            f.write(save.reason, "Drone groups saved.", save.make, cx)
        });
    }
}

/// Ask EVE for the assets of those logged in, if it may have newer ones.
fn ask(logins: &[Login]) -> Kept {
    let everyone: Vec<_> = logins.iter().map(|l| (l.id, l.name.clone())).collect();
    let disk = Disk::shared();
    load::refresh(&Esi, &disk, disk.kept(), &everyone, |_| {})
}

/// The ships of each character with drones in their bay, by name.
fn ships(kept: &Kept) -> HashMap<u64, Arc<Vec<Ship>>> {
    const DRONE: u32 = 18;
    let types = crate::eve_data::types();
    let tree = Tree::of(kept);
    let places = places(&tree);
    let of = |holding: &Holding| {
        let mut bays: HashMap<u64, Vec<Bay>> = HashMap::new();
        for item in holding.items.iter().filter(|i| i.flag == "DroneBay") {
            let group = types.group_of(item.kind).filter(|g| g.category == DRONE);
            if let (Some(group), Some(kind)) = (group, types.get(item.kind)) {
                bays.entry(item.at).or_default().push(Bay {
                    id: item.id,
                    kind: item.kind,
                    name: kind.name.clone(),
                    category: group.id,
                    quantity: item.quantity,
                });
            }
        }
        let ships = holding.items.iter().filter(|i| types.is_ship(i.kind));
        let mut ships: Vec<Ship> = ships
            .filter_map(|ship| {
                let mut bays = bays.remove(&ship.id)?;
                bays.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
                let name = types.get(ship.kind)?.name.clone();
                let given = holding.given.get(&ship.id);
                let given = given.map(|g| format!(" \"{g}\"")).unwrap_or_default();
                let place = places.get(&ship.id);
                let place = place.map(|p| format!(", {p}")).unwrap_or_default();
                let count = drones_count(bays.iter().map(|b| b.quantity).sum());
                Some(Ship {
                    id: ship.id,
                    kind: ship.kind,
                    label: format!("{name}{given}, {count}{place}"),
                    name,
                    bays,
                })
            })
            .collect();
        ships.sort_by(|a, b| (&a.label, a.id).cmp(&(&b.label, b.id)));
        (holding.id, Arc::new(ships))
    };
    kept.holdings.iter().map(|h| of(h)).collect()
}

/// The place each thing is in, however deep.
fn places(tree: &Tree) -> HashMap<u64, &str> {
    let mut all = HashMap::new();
    for place in &tree.places {
        let mut left = place.inside.clone();
        while let Some(thing) = left.pop().map(|i| &tree.things[i]) {
            all.insert(thing.id, place.name.as_str());
            left.extend(&thing.inside);
        }
    }
    all
}

fn drones_count(n: u64) -> String {
    match n {
        1 => "1 drone".into(),
        n => format!("{n} drones"),
    }
}

/// How long ago a time in Unix time was.
fn ago(then: i64) -> String {
    match (now() - then) / 60 {
        ..=0 => "just now".into(),
        1 => "a minute ago".into(),
        m @ 2..60 => format!("{m} minutes ago"),
        m if m < 120 => "an hour ago".into(),
        m => format!("{} hours ago", m / 60),
    }
}

/// Drawing.
impl DroneGroups {
    /// Pictures that aren't there yet are asked for.
    fn want_pictures(&self, ship: Option<&Ship>, side: u32, cx: &mut Context<Self>) {
        let kinds = ship.into_iter().flat_map(|s| {
            let bays = s.bays.iter().map(|b| b.kind);
            bays.chain([s.kind])
        });
        let kinds: HashSet<u32> = kinds.collect();
        let items = kinds.into_iter().map(|k| (Picture::Item(k), side));
        let pilots = self.shared.pilots.read(cx);
        if let Some(missing) = pilots.missing_pictures(Viewer::Drones, items.collect()) {
            let pilots = self.shared.pilots.clone();
            cx.defer(move |cx| {
                pilots.update(cx, |p, cx| {
                    p.open(Viewer::Drones, cx);
                    p.want(Viewer::Drones, missing, cx);
                })
            });
        }
    }

    fn face(
        &self,
        item: u32,
        side: u32,
        instead: impl Into<Icon>,
        t: &Tokens,
        cx: &App,
    ) -> gpui::Div {
        let pilots = self.shared.pilots.read(cx);
        let face = match pilots.drawn(Picture::Item(item), side) {
            Drawn::There(face) => Some(face),
            _ => None,
        };
        picture(face, size::ASSET_PICTURE, instead, color(t.text_secondary))
    }

    /// Why there are no drones of the character to show, or no new ones.
    fn trouble(&self, cx: &App) -> Option<gpui::Div> {
        let files = self.files.read(cx);
        let who = files.picked(Who::Character)?;
        let there = self.ships.get(&who.id);
        let logged = match &self.logins {
            Known::Read(logins) => logins.iter().any(|l| l.id == who.id),
            _ => true,
        };
        let problem = self
            .kept
            .troubles
            .iter()
            .find(|(name, _)| *name == who.name);
        let again = matches!(
            problem,
            Some((
                _,
                Problem::Lacks(_) | Problem::TakenBack | Problem::NotLoggedIn
            ))
        );
        let line = || row().gap(size::S12);
        if !logged || again {
            let say = format!("Log in with EVE as {} to see its drones.", who.name);
            let logins = self.shared.logins.clone();
            let button = Button::new("log-in", "Log In with EVE")
                .disabled(logins.read(cx).busy_shown)
                .on_click(move |_, _, cx| logins.update(cx, |l, cx| l.log_in(cx)));
            return Some(line().child(Note::new(say, Tone::Normal)).child(button));
        }
        let (say, tone) = match (there, &self.logins, problem) {
            (None, Known::Trouble(problem), _) | (_, _, Some((_, problem))) => {
                (problem.to_string(), Tone::Negative)
            }
            (None, ..) => ("Asking EVE for the drones…".into(), Tone::Secondary),
            (Some(ships), ..) if ships.is_empty() => {
                let say = format!("{} has no ship with drones in it.", who.name);
                (say, Tone::Secondary)
            }
            _ => return None,
        };
        Some(line().child(Note::new(say, tone)))
    }

    /// Something to drag: all drones of a kind, or one.
    fn grab(&self, id: ElementId, account: u64, drones: &[&Bay]) -> gpui::Stateful<gpui::Div> {
        let dragged = Dragged {
            account,
            drones: drones.iter().map(|b| b.id).collect(),
            name: drones[0].name.clone().into(),
            category: drones[0].category,
            count: drones.iter().map(|b| b.quantity).sum(),
        };
        div()
            .id(id)
            .cursor_grab()
            .on_drag(dragged, |d, _, window, cx| {
                commit_typing(window, cx);
                let label = d.label().into();
                cx.new(|_| Ghost(label))
            })
    }

    /// The drones of a group in the ship, a line for each kind.
    fn drones(&self, account: u64, bays: &[&Bay], side: u32, t: &Tokens, cx: &App) -> gpui::Div {
        let mut kinds: BTreeMap<&str, Vec<&Bay>> = BTreeMap::new();
        for bay in bays {
            kinds.entry(&bay.name).or_default().push(bay);
        }
        let lines = kinds.into_iter().map(|(name, bays)| {
            let kind = bays[0].kind;
            let label = match bays.iter().map(|b| b.quantity).sum::<u64>() {
                1 => name.to_string(),
                n => format!("{name} × {n}"),
            };
            let all = self
                .grab(("drones", kind).into(), account, &bays)
                .flex_none()
                .w(size::DRONE_NAME)
                .hover(|s| s.text_color(color(t.text_strong)))
                .child(Truncated::new(("drones-name", kind), label));
            let each = bays.iter().map(|bay| {
                let count = (bay.quantity > 1).then(|| {
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .px(size::S2)
                        .bg(color(t.surface_sunken))
                        .text_size(text::DETAIL)
                        .line_height(size::ICON)
                        .child(bay.quantity.to_string())
                });
                let one = self.grab(("drone", bay.id).into(), account, &[bay]);
                one.relative()
                    .border_1()
                    .border_color(color(t.divider))
                    .hover(|s| s.border_color(color(t.border_primary)))
                    .child(self.face(bay.kind, side, IconName::Drone, t, cx))
                    .children(count)
            });
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .min_h(size::FORM_ROW)
                .child(all)
                .child(row().flex_1().min_w_0().gap(size::S4).children(each))
        });
        column(size::S2).children(lines)
    }

    /// A section that drones can be dropped on.
    fn section(
        &self,
        id: impl Into<ElementId>,
        account: u64,
        to: Target,
        takes: Option<Group>,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (over, on) = (color(t.selected), color(t.border_primary));
        let fits = move |d: &Dragged| {
            let group = takes.as_ref();
            d.account == account && group.is_none_or(|g| g.takes(d.category))
        };
        div()
            .id(id)
            .flex_none()
            .border_1()
            .border_color(color(t.divider))
            .drag_over::<Dragged>(move |s, d, _, _| match fits(d) {
                true => s.bg(over).border_color(on),
                false => s,
            })
            .on_drop(cx.listener(move |this, d: &Dragged, window, cx| {
                this.dropped(d, to, window, cx);
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn group(
        &self,
        account: u64,
        draft: &Draft,
        group: &Group,
        ship: Option<&Ship>,
        side: u32,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = group.key;
        let bays = ship.map(|s| s.bays.iter()).into_iter().flatten();
        let here: Vec<&Bay> = bays.filter(|b| group.drones.contains(&b.id)).collect();
        let elsewhere = group.drones.len() - here.len();
        let mut says = Vec::new();
        if !here.is_empty() {
            says.push(drones_count(here.iter().map(|b| b.quantity).sum()));
        }
        if elsewhere > 0 {
            says.push(match ship {
                Some(_) => format!("{elsewhere} not in this ship"),
                None => drones_count(elsewhere as u64),
            });
        }
        let was_empty = draft.file.group(key).is_some_and(|g| g.drones.is_empty());
        if group.drones.is_empty() {
            says.push(match was_empty {
                true => "no drones".into(),
                false => "not saved without a drone".into(),
            });
        }
        let on = |f: fn(&mut Self, u64, usize, &mut Window, &mut Context<Self>)| {
            cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                f(this, account, key, window, cx)
            })
        };
        let favorite = ship.map(|ship| {
            let (kind, name) = (ship.kind, &ship.name);
            let its = draft.now.ships.get(&kind) == Some(&Use::Group(key));
            let id = ("favorite", key);
            let is = format!("Favorite for {name}");
            let button = match its {
                true if self.wide => Button::new(id, is).icon(IconName::StarFill),
                true => Button::icon_only(id, IconName::StarFill, is),
                false => Button::icon_only(
                    id,
                    IconName::Star,
                    format!("Make It the Favorite for {name}"),
                ),
            };
            button
                .bare()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(account, cx, |a| {
                        let uses = if its { Use::None } else { Use::Group(key) };
                        a.ships.insert(kind, uses);
                        Ok(())
                    });
                }))
        });
        let typing = self.renaming == Some((account, key));
        let title = match typing {
            true => div().flex_1().child(
                TextInput::new(&self.name).accessibility_label(format!("Name of {}", group.name)),
            ),
            false => div()
                .min_w_0()
                .text_size(text::BODY)
                .text_color(color(t.text_strong))
                .child(Truncated::new(("group-name", key), group.name.clone())),
        };
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::S4)
            .children(favorite)
            .child(
                Button::icon_only(
                    ("rename", key),
                    icons::EDIT,
                    format!("Rename {}", group.name),
                )
                .bare()
                .small()
                .on_click(on(Self::rename)),
            )
            .child(
                Button::icon_only(
                    ("remove", key),
                    icons::REMOVE,
                    format!("Remove {}", group.name),
                )
                .bare()
                .small()
                .on_click(on(|this, account, key, _, cx| {
                    this.change(account, cx, |a| {
                        a.remove(key);
                        Ok(())
                    });
                })),
            );
        let head = head(t)
            .child(title)
            .child(note(says.join(", ")))
            .child(div().flex_1())
            .child(buttons);
        self.section(
            ("group", key),
            account,
            Target::Group(key),
            Some(group.clone()),
            t,
            cx,
        )
        .child(head)
        .children(ship.map(|_| {
            inside().child(match here.is_empty() {
                true => nothing("Drop drones here."),
                false => self.drones(account, &here, side, t, cx),
            })
        }))
        .into_any_element()
    }

    /// The sections, top to bottom.
    fn groups(
        &self,
        account: u64,
        draft: &Draft,
        ship: Option<&Ship>,
        side: u32,
        t: &Tokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let bays = ship.map(|s| s.bays.iter()).into_iter().flatten();
        let free: Vec<&Bay> = bays.filter(|b| draft.now.of(b.id).is_none()).collect();
        let none = ship.map(|_| {
            let count = drones_count(free.iter().map(|b| b.quantity).sum());
            let title = div()
                .text_color(color(t.text_strong))
                .child("Not in a Group");
            self.section("no-group", account, Target::NoGroup, None, t, cx)
                .child(head(t).child(title).child(note(count)))
                .child(inside().child(match free.is_empty() {
                    true => nothing("All of this ship's drones are in groups."),
                    false => self.drones(account, &free, side, t, cx),
                }))
        });
        let groups = draft.now.groups.iter();
        let groups = groups.map(|g| self.group(account, draft, g, ship, side, t, cx));
        let typed = !self.new_name.read(cx).value().trim().is_empty();
        let new = self
            .section("new-group", account, Target::New, None, t, cx)
            .border_dashed()
            .border_color(color(t.border_control))
            .flex()
            .items_center()
            .gap(size::S8)
            .p(size::S8)
            .child(
                div().flex_1().child(
                    TextInput::new(&self.new_name)
                        .placeholder("New group: a name, or drop drones")
                        .accessibility_label("Name of the New Group"),
                ),
            )
            .child(
                Button::new("add-group", "Add Group")
                    .disabled(!typed)
                    .on_click(cx.listener(|this, _, window, cx| this.add_typed(window, cx))),
            );
        column(size::S12).children(none).children(groups).child(new)
    }

    fn foot(&self, account: u64, draft: &Draft, t: &Tokens, cx: &Context<Self>) -> gpui::Div {
        let changed = self.changed(cx).into_iter().find(|(o, _)| o.id == account);
        let can = self.files.read(cx).can_write() && self.saving.is_none();
        let row = SaveRow {
            changes: changed.and_then(|(o, n)| changes_on(n, &[&o.name], "accounts")),
            problem: self.problem.clone(),
            // Also a group that's not saved, without a drone.
            can_discard: draft.now != draft.file && self.saving.is_none(),
            can_save: changed.is_some() && can,
            ..SaveRow::default()
        };
        let (discard, save) = (cx.entity(), cx.entity());
        let row = row.draw(
            move |cx| discard.update(cx, |this, cx| this.discard(account, cx)),
            move |cx| save.update(cx, |this, cx| this.save(account, cx)),
        );
        div()
            .flex_none()
            .px(size::S16)
            .py(size::S8)
            .border_t(size::LINE)
            .border_color(color(t.divider))
            .child(row)
    }
}

/// The bar over a section's drones.
fn head(t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(size::S8)
        .min_h(size::CONTROL)
        .px(size::S8)
        .bg(color(t.surface_raised))
        .text_size(text::BODY)
}

fn note(says: impl Into<SharedString>) -> gpui::Div {
    div()
        .flex_none()
        .child(Note::new(says, Tone::Secondary).dense())
}

/// A line where a section has no drones.
fn nothing(says: &'static str) -> gpui::Div {
    row()
        .min_h(size::FORM_ROW)
        .child(Note::new(says, Tone::Secondary))
}

fn inside() -> gpui::Div {
    div().px(size::S8).py(size::S2).text_size(text::BODY)
}

impl Render for DroneGroups {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        self.wide = window.viewport_size().width >= size::DRONES_WIDE;
        let ship = self.shown(cx);
        let character = self.character(cx);
        let ships = character.and_then(|c| self.ships.get(&c)).cloned();
        let items = ships.iter().flat_map(|s| s.iter());
        let items: Vec<_> = items.map(|s| Choice::new(s.id, s.label.clone())).collect();
        let some = !items.is_empty();
        let picked = ship.as_ref().map(|s| s.id);
        self.ship.set(items, picked.as_ref(), window, cx);
        let side = f32::from(size::ASSET_PICTURE) * window.scale_factor();
        let side = side.round() as u32;
        self.want_pictures(ship.as_ref(), side, cx);

        let account = self.account(cx);
        let read = account.and_then(|a| Some((a, self.drafts.get(&a)?)));
        let files = self.files.read(cx);
        let its = account.and_then(|a| files.owners(Who::Account).iter().find(|o| o.id == a));
        let modified = self.kept.holdings.iter().find(|h| Some(h.id) == character);
        let help = some.then(|| {
            let shared = its.map(|o| format!(" {}'s characters share its groups.", o.name));
            let listed = modified.map(|h| format!(" EVE listed the drones {}.", ago(h.modified)));
            let say = "Drag a drone to a group, or its name for all of them.";
            let say = [
                say.into(),
                shared.unwrap_or_default(),
                listed.unwrap_or_default(),
            ];
            Note::new(say.concat(), Tone::Secondary)
        });
        let picker = ship.as_ref().map(|s| {
            div()
                .flex()
                .items_center()
                .gap(size::S8)
                .child(self.face(s.kind, side, icons::ship(), &t, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Dropdown::new(&self.ship).accessibility_label("Ship")),
                )
        });
        let (groups, foot) = match read {
            Some((account, Ok(draft))) => (
                self.groups(account, draft, ship.as_ref(), side, &t, cx),
                Some(self.foot(account, draft, &t, cx)),
            ),
            Some((_, Err(e))) => (div().child(Note::new(e.clone(), Tone::Negative)), None),
            None => {
                let say = match (character, account) {
                    (Some(_), None) => {
                        "Its account isn't known yet. Drag it to its account on the left, or use \
                         Detect Account in Sync."
                    }
                    _ => "",
                };
                (div().child(Note::new(say, Tone::Secondary)), None)
            }
        };
        let body = column(size::S12)
            .p(size::S16)
            .children(picker)
            .children(self.trouble(cx))
            .children(help)
            .child(groups)
            .overflow_y_scrollbar();
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(div().flex_1().min_h_0().child(body))
            .children(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::load::tests::item;

    #[test]
    fn a_ship_has_the_drones_in_its_bay() {
        const JITA: u64 = 60003760;
        let mut holding = Holding {
            id: 1,
            name: "Ana Prime".into(),
            items: vec![
                item(10, 24700, 1, JITA, "station", "Hangar"),
                item(11, 2456, 1, 10, "item", "DroneBay"),
                item(12, 2185, 5, 10, "item", "DroneBay"),
                // In the cargo, beside the ship, and ammunition.
                item(13, 2456, 1, 10, "item", "Cargo"),
                item(14, 2456, 1, JITA, "station", "Hangar"),
                item(15, 215, 9, 10, "item", "DroneBay"),
                item(16, 587, 1, JITA, "station", "Hangar"),
            ],
            ..Holding::default()
        };
        holding.given.insert(10, "Slow Roller".into());
        let kept = Kept {
            holdings: vec![Arc::new(holding)],
            ..Kept::default()
        };
        let all = ships(&kept);
        let [ship] = &all[&1][..] else {
            panic!("{all:?}")
        };
        assert!(ship.label.starts_with("Myrmidon \"Slow Roller\", 6 drones"));
        let bays: Vec<_> = ship.bays.iter().map(|b| (b.id, b.category)).collect();
        assert_eq!(bays, [(12, 100), (11, 100)]);
    }
}
