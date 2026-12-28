//! A scan to paste in a chat: as a picture, or as a link to it on
//! dscan.info.

use std::sync::atomic::Ordering;

use gpui::{App, AppContext as _, ClipboardItem, Context, Window};

use super::{Content, Scan, Scanner, SharedLink};
use crate::dscan_site;
use crate::panel::kit::Act;
use crate::panel::theme::tokens;
use crate::panel::tokens::{Rgb, Tokens};
use crate::pilots;
use crate::scanner::clipboard::{Clipboard, Put};
use crate::scanner::dscan::{distance, Filter, Section};
use crate::scanner::picture::{Colours, Look, Picture, Table};
use crate::scanner::pilots::{Column, Roster, Total};
use crate::scanner::thousands;
use crate::text_render::TextFont;

/// Columns of a d-scan's parts.
const STACKS: usize = 3;
/// Alliances or corporations listed beside the pilots.
const TOTALS: usize = 20;

impl Scanner {
    /// Copy the scan shown as a picture, all its rows included.
    pub(super) fn copy_image(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.is_making() {
            return;
        }
        // Who's a friend is the player's own: no flags in it, nor an order
        // that tells.
        let mut columns = self.columns(cx);
        columns.retain(|c| *c != Column::Standing);
        // Sorted here: the rows shown may be in an order from before.
        let order = match self.sort(cx) {
            (Column::Standing, _) => (Column::Danger, true),
            order => order,
        };
        let Some(scan) = self.scan() else { return };
        let id = scan.id;
        let picture = Picture {
            title: title(scan),
            stacks: match &scan.content {
                Content::Pilots { roster, .. } => {
                    let mut roster = roster.clone();
                    roster.sort(order, pilots::now());
                    self::pilots(&roster, &columns)
                }
                Content::DScan { sections, .. } => d_scan(sections),
            },
            colours: colours(&tokens(window, cx)),
            scale: window.scale_factor().max(1.),
        };
        let asking = self.clipboard.as_ref().map(Clipboard::asking);
        let still_wanted = self.unless_a_text_is_copied(cx);
        let work = cx.background_spawn(async move {
            let font = TextFont::load_or_bundled(Some("eve:evesansneue-regular"));
            let png = picture.png(&font)?;
            if !still_wanted() {
                return Ok(false);
            }
            match asking {
                Some(asking) => asking.put(Put::Png(png.into())).map(|()| true),
                None => Err(anyhow::anyhow!("the clipboard can't be reached")),
            }
        });
        self.begin(id, |scan| &mut scan.copying, cx);
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |s, cx| {
                if let Some(scan) = s.scan_mut(id) {
                    scan.copying = match done {
                        Ok(true) => Act::done(),
                        _ => Act::Ready,
                    };
                }
                if let Err(e) = done {
                    s.problem = Some(format!("The image wasn't copied: {e:#}."));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A button's job for the scan `id` begins.
    fn begin(&mut self, id: u64, which: fn(&mut Scan) -> &mut Act, cx: &mut Context<Self>) {
        let act = self.scan_mut(id).map(|scan| which(scan).begin());
        self.copies_anew();
        if let (Some(scan), Some(act)) = (self.scan_mut(id), act) {
            *which(scan) = act;
        }
        cx.notify();
    }

    /// Whether what's being made from now on may go to the clipboard: not in the
    /// place of a call for help that was copied meanwhile.
    fn unless_a_text_is_copied(&self, cx: &App) -> impl Fn() -> bool + Send + Clone + 'static {
        let texts = self.shared.tackled.read(cx).texts();
        let before = texts.load(Ordering::Relaxed);
        move || texts.load(Ordering::Relaxed) == before
    }

    /// Put the scan shown on dscan.info, all that was copied, and its link on
    /// the clipboard. One that's there already isn't posted again.
    pub(super) fn share(&mut self, cx: &mut Context<Self>) {
        if self.is_making() {
            return;
        }
        let Some(scan) = self.scan() else { return };
        let (id, there) = (scan.id, scan.link.as_ref().map(|l| l.url.clone()));
        let copied = there.is_none().then(|| scan.copied.clone());
        let asking = self.clipboard.as_ref().map(Clipboard::asking);
        self.begin(id, |scan| &mut scan.sharing, cx);
        let still_wanted = self.unless_a_text_is_copied(cx);
        let wanted_then = still_wanted.clone();
        let work = cx.background_spawn(async move {
            let link = match (there, copied) {
                (Some(link), _) => link,
                (None, copied) => {
                    let text = copied.map(|c| c.text()).unwrap_or_default();
                    dscan_site::share(&text)?.url()
                }
            };
            // The game may have the focus by now: then only this way works.
            let asking = asking.filter(|_| still_wanted());
            let put = asking.map(|a| a.put(Put::Text(link.as_str().into())));
            Ok((link, put.is_some_and(|put| put.is_ok())))
        });
        cx.spawn(async move |this, cx| {
            let done: Result<(String, bool), dscan_site::Trouble> = work.await;
            let _ = this.update(cx, |s, cx| {
                let mut act = Act::Ready;
                match done {
                    Ok((link, copied)) => {
                        if wanted_then() {
                            act = Act::done();
                            if !copied {
                                let link = ClipboardItem::new_string(link.clone());
                                cx.write_to_clipboard(link);
                            }
                        }
                        let of_dscan = s.scans.iter().find(|scan| scan.id == id);
                        // One of something else isn't what a call for help needs.
                        if let Some(held) = of_dscan.and_then(|scan| scan.held.as_ref()) {
                            let link = link.clone();
                            (s.shared.tackled).update(cx, |t, _| t.shared_dscan(held, link));
                        }
                        if let Some(scan) = s.scan_mut(id) {
                            let at = pilots::now();
                            scan.link.get_or_insert(SharedLink { url: link, at });
                        }
                    }
                    // Its own words, as they end.
                    Err(e @ dscan_site::Trouble::Refused(_)) => s.problem = Some(e.to_string()),
                    Err(e) => s.problem = Some(format!("No link to the scan: {e}.")),
                }
                if let Some(scan) = s.scan_mut(id) {
                    scan.sharing = act;
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn title(scan: &Scan) -> String {
    match &scan.content {
        Content::Pilots { roster, .. } => {
            let count = match roster.order.len() {
                1 => "1 Pilot".to_string(),
                n => format!("{} Pilots", thousands(n as u64)),
            };
            format!("{count}, {} EVE Time", scan.at)
        }
        Content::DScan {
            scan: d_scan,
            filter,
            ..
        } => {
            let place = d_scan.system.map(|s| format!(" in {s}"));
            let place = place.unwrap_or_default();
            let grid = match filter {
                Filter::All => "",
                Filter::OnGrid => ", On Grid",
                Filter::OffGrid => ", Off Grid",
            };
            format!("D-Scan{place}{grid}, {} EVE Time", scan.at)
        }
    }
}

fn pilots(roster: &Roster, columns: &[Column]) -> Vec<Vec<Table>> {
    let now = pilots::now();
    let table = Table {
        headers: columns.iter().map(|c| c.title().to_string()).collect(),
        columns: columns
            .iter()
            .map(|c| {
                if c.is_number() {
                    Look::Number
                } else {
                    Look::Text
                }
            })
            .collect(),
        rows: roster
            .order
            .iter()
            .map(|&i| {
                let cells = roster.row(&roster.pilots[i], columns, now);
                cells.iter().map(|c| c.text().to_string()).collect()
            })
            .collect(),
        ..Table::default()
    };
    let totals = [
        ("Alliances", &roster.alliances),
        ("Corporations", &roster.corporations),
        ("Militias", &roster.militias),
    ];
    let totals = totals
        .into_iter()
        .filter(|(_, of)| !of.is_empty())
        .map(|(title, of)| Table {
            title: format!("{title} ({})", thousands(of.len() as u64)),
            columns: vec![Look::Text, Look::Number],
            rows: of
                .iter()
                .take(TOTALS)
                .map(|Total { name, count, .. }| vec![name.clone(), thousands(*count as u64)])
                .collect(),
            ..Table::default()
        })
        .collect();
    vec![vec![table], totals]
}

fn d_scan(sections: &[Section]) -> Vec<Vec<Table>> {
    let mut stacks: Vec<(usize, Vec<Table>)> = vec![(0, Vec::new()); STACKS];
    for section in sections {
        let rows = section.lines.iter().map(|line| {
            let amount = match (line.count, line.distance) {
                (Some(count), _) => thousands(count.all as u64),
                (None, Some(metres)) => distance(metres),
                (None, None) => String::new(),
            };
            vec![line.name.clone(), line.detail.clone(), amount]
        });
        let table = Table {
            title: format!(
                "{} ({})",
                section.title,
                thousands(section.count.all as u64)
            ),
            columns: vec![Look::Text, Look::Detail, Look::Number],
            rows: rows.collect(),
            ..Table::default()
        };
        let shortest = (0..STACKS).min_by_key(|&i| stacks[i].0).unwrap_or(0);
        stacks[shortest].0 += table.rows.len() + 2;
        stacks[shortest].1.push(table);
    }
    stacks.into_iter().map(|(_, tables)| tables).collect()
}

fn colours(t: &Tokens) -> Colours {
    let split = |Rgb(c): Rgb| ((c >> 16) as u8, (c >> 8) as u8, c as u8);
    Colours {
        background: split(t.surface),
        line: split(t.divider),
        title: split(t.text_strong),
        text: split(t.text),
        secondary: split(t.text_secondary),
    }
}
