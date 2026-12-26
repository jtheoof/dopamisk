//! The dialogs with "Don't show again", in a table with a column for each
//! account: which ones it doesn't see. Changes wait for Save.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{relative, uniform_list, AnyElement, UniformListScrollHandle};

use super::files::Owner;
use super::*;
use crate::eve_settings::confirmations::{self as dialogs, Kind};
use crate::eve_settings::edit;
use crate::panel::kit::{
    picture, ButtonRow, Checkbox, InputEvent, InputState, Tabs, TextInput, Tip as _,
};

const TABS: [&str; 6] = [
    "All",
    "Silenced",
    "Questions",
    "Warnings",
    "Notices",
    "Welcome Pages",
];

/// How much there is to see of a box that can't be ticked.
const CANNOT: f32 = 0.4;
/// The height of the lines in a row, by their text's.
const LINES: f32 = 1.3;

/// A dialog, in the list or only in an account's settings.
struct Row {
    key: String,
    title: SharedString,
    /// In one line, and as it is.
    line: SharedString,
    body: SharedString,
    /// None for one that isn't in the list.
    kind: Option<Kind>,
    /// Whether the answer it's silenced with is known.
    known: bool,
    /// What's searched.
    words: String,
}

pub struct Confirmations {
    files: Entity<Files>,
    shared: Shared,
    search: Entity<InputState>,
    tab: usize,
    rows: Rc<Vec<Row>>,
    /// Those the search and the tab leave, by their index.
    seen: Vec<usize>,
    /// What each account has silenced, by its ID, as in its file.
    silenced: HashMap<u64, BTreeSet<String>>,
    /// The accounts whose files couldn't be read.
    problems: Vec<String>,
    /// Not saved yet, by account and dialog. Never the same as in the file.
    edits: BTreeMap<(u64, String), bool>,
    revision: Option<u64>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl Page for Confirmations {
    const TITLE: &'static str = "Confirmations";
    const ORDER: u8 = 40;
    const WHO: Option<Who> = None;

    fn new(
        files: &Entity<Files>,
        shared: &Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            cx.observe(files, |this, _, cx| {
                this.read(cx);
                cx.notify();
            }),
            cx.observe(&shared.pilots, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.sift(cx);
                    this.to_top();
                    cx.notify();
                }
            }),
        ];
        let mut page = Confirmations {
            files: files.clone(),
            shared: shared.clone(),
            search,
            tab: 0,
            rows: Rc::default(),
            seen: Vec::new(),
            silenced: HashMap::new(),
            problems: Vec::new(),
            edits: BTreeMap::new(),
            revision: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        };
        page.read(cx);
        page
    }
}

/// What the accounts have silenced, or why that isn't known.
type Found = Vec<(u64, String, Result<BTreeSet<String>, String>)>;

/// "Close Window Stack Prompt", of a dialog that only has a key.
fn spaced(key: &str) -> String {
    let mut out = String::new();
    let mut last = ' ';
    for c in key.chars() {
        let c = if c == '_' { ' ' } else { c };
        if c.is_uppercase() && last.is_lowercase() {
            out.push(' ');
        }
        out.push(c);
        last = c;
    }
    out
}

/// The list, and those of `found` that aren't in it.
fn rows(found: &Found) -> Vec<Row> {
    let row = |key: &str, title: &str, body: &str, kind, known| Row {
        key: key.into(),
        title: title.to_string().into(),
        line: body.split_whitespace().collect::<Vec<_>>().join(" ").into(),
        body: body.to_string().into(),
        kind,
        known,
        words: format!("{title} {body} {key}").to_lowercase(),
    };
    let all = dialogs::all();
    let mut rows: Vec<Row> = (all.iter())
        .map(|d| row(&d.key, &d.title, &d.body, Some(d.kind), d.answer.is_some()))
        .collect();
    let silenced = found.iter().filter_map(|(_, _, s)| s.as_ref().ok());
    let others: BTreeSet<&String> = silenced
        .flatten()
        .filter(|key| !all.iter().any(|d| d.key == **key))
        .collect();
    let says = "Silenced in the game. Dopamisk can only show it again.";
    rows.extend((others.into_iter()).map(|key| row(key, &spaced(key), says, None, false)));
    rows.sort_by_key(|r| r.title.to_lowercase());
    rows
}

impl Confirmations {
    /// Read the accounts' files, if they may have changed.
    fn read(&mut self, cx: &mut Context<Self>) {
        let files = self.files.read(cx);
        let revision = files.revision;
        if !files.loaded() || self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        let accounts: Vec<Owner> = files.owners(Who::Account).to_vec();
        let task = cx.background_spawn(async move {
            let read = |o: Owner| {
                let silenced = edit::read(&o.file).map(|root| dialogs::silenced(&root));
                (o.id, o.name, silenced)
            };
            let found: Found = accounts.into_iter().map(read).collect();
            (rows(&found), found)
        });
        cx.spawn(async move |this, cx| {
            let (rows, found) = task.await;
            let _ = this.update(cx, |page, cx| {
                if page.revision == Some(revision) {
                    page.take(rows, found, cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, rows: Vec<Row>, found: Found, cx: &mut Context<Self>) {
        self.rows = Rc::new(rows);
        self.silenced.clear();
        self.problems.clear();
        for (id, name, silenced) in found {
            match silenced {
                Ok(silenced) => drop(self.silenced.insert(id, silenced)),
                Err(e) => self.problems.push(format!("{name}: {e}")),
            }
        }
        // Those that were saved, or are of an account that's gone.
        let silenced = &self.silenced;
        (self.edits)
            .retain(|(id, key), on| silenced.get(id).is_some_and(|s| s.contains(key) != *on));
        self.sift(cx);
        cx.notify();
    }

    fn is_on(&self, account: u64, key: &str) -> bool {
        let saved = || self.silenced.get(&account).is_some_and(|s| s.contains(key));
        let edit = self.edits.get(&(account, key.to_string()));
        edit.copied().unwrap_or_else(saved)
    }

    /// Whether an account has it silenced in its file, or would.
    fn somewhere(&self, key: &str) -> bool {
        self.silenced.values().any(|s| s.contains(key))
            || self.edits.iter().any(|((_, k), on)| k == key && *on)
    }

    /// Which rows the search and the tab leave.
    fn sift(&mut self, cx: &App) {
        let term = self.search.read(cx).value().trim().to_lowercase();
        let words: Vec<&str> = term.split_whitespace().collect();
        let fits = |row: &Row| {
            let silenced = self.somewhere(&row.key);
            let of_tab = match self.tab {
                0 => true,
                1 => silenced,
                2 => row.kind == Some(Kind::Question),
                3 => row.kind == Some(Kind::Warning),
                4 => row.kind == Some(Kind::Notice),
                _ => row.kind == Some(Kind::Welcome),
            };
            // One that can't be silenced is only of use where it is, or to
            // tell who looks for it.
            of_tab
                && (row.known || silenced || !words.is_empty())
                && words.iter().all(|w| row.words.contains(w))
        };
        let rows = self.rows.iter().enumerate();
        self.seen = rows.filter(|(_, r)| fits(r)).map(|(i, _)| i).collect();
    }

    fn to_top(&self) {
        self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    /// Whether it may be ticked: its answer is known, or in the file.
    fn may(&self, account: u64, row: &Row) -> bool {
        let silenced = self.silenced.get(&account);
        silenced.is_some_and(|s| row.known || s.contains(&row.key))
    }

    fn set(&mut self, accounts: &[u64], row: usize, on: bool, cx: &mut Context<Self>) {
        let rows = self.rows.clone();
        let Some(row) = rows.get(row) else { return };
        for &id in accounts {
            if !self.may(id, row) {
                continue;
            }
            let saved = self.silenced[&id].contains(&row.key);
            let edit = (id, row.key.clone());
            match saved == on {
                true => self.edits.remove(&edit),
                false => self.edits.insert(edit, on),
            };
        }
        // The rows stay where they are, also on the tab of those silenced.
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let mut changes: HashMap<PathBuf, BTreeMap<String, bool>> = HashMap::new();
        for owner in self.files.read(cx).owners(Who::Account) {
            let its = self.edits.iter().filter(|((id, _), _)| *id == owner.id);
            let its: BTreeMap<_, _> = its.map(|((_, key), on)| (key.clone(), *on)).collect();
            if !its.is_empty() {
                changes.insert(owner.file.clone(), its);
            }
        }
        let accounts = match changes.len() {
            0 => return,
            1 => "1 account".to_string(),
            n => format!("{n} accounts"),
        };
        let done = format!("Saved the confirmations of {accounts}.");
        let make = move || {
            let paths: Vec<PathBuf> = changes.keys().cloned().collect();
            edit::stage(&paths, |path, root| dialogs::change(root, &changes[path]))
        };
        (self.files).update(cx, |f, cx| f.write("confirmations", done, make, cx));
    }

    /// "3 changes, on Main and Miners"
    fn unsaved(&self, accounts: &[Owner]) -> String {
        let of = |o: &&Owner| self.edits.keys().any(|(id, _)| *id == o.id);
        let names: Vec<&str> = accounts.iter().filter(of).map(|o| &*o.name).collect();
        let on = match names[..] {
            [] => return "No changes.".into(),
            [one] => one.to_string(),
            [one, two] => format!("{one} and {two}"),
            _ => format!("{} accounts", names.len()),
        };
        let changes = match self.edits.len() {
            1 => "1 change".to_string(),
            n => format!("{n} changes"),
        };
        format!("{changes}, on {on}. Every settings profile is backed up first.")
    }

    fn header(&self, accounts: &[Owner], window: &mut Window, cx: &mut App) -> gpui::Div {
        let t = tokens(window, cx);
        let side = picker::face_side(window);
        picker::want_faces(&self.files, side, &self.shared, cx);
        let pilots = self.shared.pilots.read(cx);
        let column = || {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .justify_end()
                .w(size::DIALOG_ACCOUNT)
        };
        let accounts = accounts.iter().map(|o| {
            let says = match o.note.is_empty() {
                true => o.name.clone(),
                false => format!("{}\n{}", o.name, o.note),
            };
            let face = picker::face_of(o, side, pilots);
            let ink = color(t.text_secondary);
            column()
                .id(("account", o.id))
                .child(picture(face, size::ASSET_PICTURE, icons::portrait(), ink))
                .child(
                    div()
                        .max_w_full()
                        .px(size::S2)
                        .truncate()
                        .child(short(&o.name)),
                )
                .tip(says)
        });
        div()
            .flex()
            .flex_none()
            .h(size::DIALOG_HEADER)
            .pb(size::S4)
            .text_size(text::DETAIL)
            .border_b(size::LINE)
            .border_color(color(t.divider))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_end()
                    .text_color(color(t.text_secondary))
                    .child("Silenced on"),
            )
            .child(column().child("All"))
            .children(accounts)
    }

    fn row(&self, at: usize, accounts: &[Owner], page: &Entity<Self>, t: &Look) -> AnyElement {
        let index = self.seen[at];
        let row = &self.rows[index];
        let may: Vec<u64> = accounts
            .iter()
            .map(|o| o.id)
            .filter(|id| self.may(*id, row))
            .collect();
        let on = may.iter().filter(|id| self.is_on(**id, &row.key)).count();
        let all = on > 0 && on == accounts.len();
        // Of those that can have it: the others are never ticked.
        let turn_on = on < may.len();
        let cell = |changed: bool, may: bool, child: Checkbox| {
            div()
                .flex()
                .flex_none()
                .w(size::DIALOG_ACCOUNT)
                .h_full()
                .items_center()
                .justify_center()
                .when(!may, |d| d.opacity(CANNOT))
                .child(
                    div()
                        .border_1()
                        .border_color(match changed {
                            true => t.changed,
                            false => gpui::transparent_black(),
                        })
                        .pl(size::S4)
                        .child(child),
                )
        };
        let set = |ids: Vec<u64>| {
            let page = page.clone();
            move |on: bool, cx: &mut App| page.update(cx, |p, cx| p.set(&ids, index, on, cx))
        };
        let set_all = set(may.clone());
        let every = Checkbox::new(("all", index))
            .accessibility_label(format!("Silence {} on all accounts", row.title))
            .checked(all)
            .some(on > 0)
            .disabled(may.is_empty())
            .on_change(move |_, _, cx| set_all(turn_on, cx));
        let each = accounts.iter().map(|o| {
            let set = set(vec![o.id]);
            let changed = self.edits.contains_key(&(o.id, row.key.clone()));
            let id = ElementId::from((ElementId::from(("on", index)), o.id.to_string()));
            let tick = Checkbox::new(id)
                .accessibility_label(format!("Silence {} on {}", row.title, o.name))
                .checked(self.is_on(o.id, &row.key))
                .disabled(!may.contains(&o.id))
                .on_change(move |on, _, cx| set(on, cx));
            cell(changed, may.contains(&o.id), tick)
        });
        let mut says = match row.body.is_empty() {
            true => row.title.to_string(),
            false => row.body.to_string(),
        };
        if !row.known && row.kind.is_some() {
            says += "\n\nDopamisk doesn't know which button EVE needs for this one: silence it in \
                     the game.";
        }
        let ink = match may.is_empty() {
            true => t.disabled,
            false => t.text,
        };
        let words = div()
            .id(("words", index))
            .flex()
            .flex_col()
            .flex_1()
            .min_w(size::DIALOG_WORDS)
            .line_height(relative(LINES))
            .pr(size::S12)
            .child(div().truncate().text_color(ink).child(row.title.clone()))
            .child(
                div()
                    .truncate()
                    .text_size(text::DETAIL)
                    .text_color(t.secondary)
                    .child(row.line.clone()),
            )
            .tip(says);
        div()
            .flex()
            .items_center()
            .w_full()
            .h(size::DIALOG_ROW)
            .border_b(size::LINE)
            .border_color(t.divider)
            .text_size(text::BODY)
            .child(words)
            .child(cell(false, !may.is_empty(), every))
            .children(each)
            .into_any_element()
    }
}

/// An account's name over its column: of one without a name, its number.
fn short(name: &str) -> SharedString {
    let short = name.strip_prefix("Account ").unwrap_or(name);
    short.to_string().into()
}

/// The colours of the rows.
struct Look {
    text: gpui::Hsla,
    secondary: gpui::Hsla,
    disabled: gpui::Hsla,
    divider: gpui::Hsla,
    changed: gpui::Hsla,
}

impl Render for Confirmations {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(window, cx);
        let accounts: Rc<Vec<Owner>> = Rc::new(self.files.read(cx).owners(Who::Account).to_vec());
        let header = self.header(&accounts, window, cx);
        let page = cx.entity();
        let on_tab = page.clone();
        let tabs = Tabs::new("dialogs", TABS)
            .selected(self.tab)
            .on_select(move |i, _, cx| {
                on_tab.update(cx, |p, cx| {
                    p.tab = i;
                    p.sift(cx);
                    p.to_top();
                    cx.notify();
                })
            });
        let least = size::DIALOG_WORDS + size::DIALOG_ACCOUNT * (accounts.len() + 1) as f32;
        let unsaved = self.unsaved(&accounts);
        let list = {
            let (page, accounts) = (page.clone(), accounts.clone());
            uniform_list("dialogs", self.seen.len(), move |range, window, cx| {
                let t = tokens(window, cx);
                let look = Look {
                    text: color(t.text),
                    secondary: color(t.text_secondary),
                    disabled: color(t.text_disabled_label),
                    divider: color(t.divider),
                    changed: color(t.border_primary),
                };
                let this = page.read(cx);
                let rows = range.filter(|at| *at < this.seen.len());
                rows.map(|at| this.row(at, &accounts, &page, &look))
                    .collect()
            })
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
        };
        let empty = (self.seen.is_empty() && !self.rows.is_empty())
            .then(|| Note::new("No dialog fits.", Tone::Secondary));
        let still = self.files.clone();
        let table = div()
            .id("dialog-table")
            // Its columns stay where they are too.
            .on_hover(move |over, _, cx| still.update(cx, |f, cx| f.pointed(*over, cx)))
            .flex_1()
            .min_h_0()
            .overflow_x_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .min_w(least)
                    // Room for the scrollbar.
                    .pr(size::SCROLLBAR)
                    .child(header)
                    .children(empty)
                    .child(list),
            )
            .vertical_scrollbar(&self.scroll);
        let any = !self.edits.is_empty();
        let can = any && self.files.read(cx).can_write();
        let (save, discard) = (page.clone(), page);
        let buttons =
            ButtonRow::new()
                .button(
                    Button::new("save", "Save")
                        .primary()
                        .disabled(!can)
                        .on_click(move |_, _, cx| save.update(cx, |p, cx| p.save(cx))),
                )
                .button(Button::new("discard", "Discard").disabled(!any).on_click(
                    move |_, _, cx| {
                        discard.update(cx, |p, cx| {
                            p.edits.clear();
                            p.sift(cx);
                            cx.notify();
                        })
                    },
                ))
                .trailing(Note::new(unsaved, Tone::Secondary));
        let search = TextInput::new(&self.search)
            .search()
            .placeholder("Search the dialogs");
        column(size::S8)
            .size_full()
            .pt(size::S12)
            .child(
                column(size::S4)
                    .px(size::S16)
                    .child(search)
                    .child(tabs)
                    .child(
                        Note::new(
                            "A silenced dialog isn't shown: EVE goes on as if you had answered \
                             Yes or OK. Sync copies the main's to your alts, unless you untick \
                             Silenced Confirmations there.",
                            Tone::Secondary,
                        )
                        .dense(),
                    )
                    .children((self.problems.iter()).map(|p| Note::new(p.clone(), Tone::Negative))),
            )
            .child(div().flex().flex_1().min_h_0().pl(size::S16).child(table))
            .child(
                div()
                    .flex_none()
                    .px(size::S16)
                    .py(size::S4)
                    .border_t(size::LINE)
                    .border_color(color(t.divider))
                    .child(buttons),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_nobody_lists_is_there_too() {
        let has = |keys: &[&str]| Ok(keys.iter().map(|k| k.to_string()).collect());
        let found = vec![
            (1, "Main".into(), has(&["AskQuitGame", "CloseEveryThing"])),
            (2, "Miners".into(), Err("no".into())),
        ];
        let rows = rows(&found);
        assert_eq!(rows.len(), dialogs::all().len() + 1);
        let new = rows.iter().find(|r| r.key == "CloseEveryThing").unwrap();
        assert_eq!(new.title, "Close Every Thing");
        assert!(!new.known);
    }
}
