//! The places of my characters, for the screens: what's kept on disk of
//! their assets, read while a map shows it. Screens observe the entity.

use std::rc::Rc;

use gpui::{prelude::*, Context};

use crate::assets::load::Disk;
use crate::assets::tree::Tree;
use crate::places::Places as Known;

#[derive(Default)]
pub struct Places {
    pub known: Rc<Known>,
    reading: bool,
}

impl Places {
    /// See what the Assets window kept last.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.reading, true) {
            return;
        }
        let known = cx.background_spawn(async { Known::new(&Tree::of(&Disk::shared().kept())) });
        cx.spawn(async move |this, cx| {
            let known = known.await;
            let _ = this.update(cx, |s, cx| {
                s.reading = false;
                if *s.known != known {
                    s.known = Rc::new(known);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
