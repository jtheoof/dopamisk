//! The region map (`dopamisk map`), a proof of concept on gpui, built
//! with the `map` feature. It runs in its own process: gpui and the
//! panel's iced each want the main thread.

pub mod data;
pub mod fonts;
mod pilots;
pub mod region;
mod view;

use crate::config::Config;
use anyhow::{anyhow, Result};
use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::borrow::Cow;
use std::rc::Rc;
use std::time::Duration;

/// How often the window checks for new positions.
const REFRESH: Duration = Duration::from_millis(500);

/// Shown when no region is asked for and no character is logged in.
const DEFAULT_REGION: &str = "The Forge";

/// Open the map window and run until it's closed. `region` is a region
/// name to open on (any case); without one the map opens where the main
/// character is, and follows them.
pub fn run(config: &Config, region: Option<&str>) -> Result<()> {
    let data = Rc::new(data::MapData::load().map_err(|e| anyhow!(e))?);
    let find_region = |name: &str| {
        data.regions
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
            .map(|r| r.id)
    };
    let pilots = pilots::Pilots::start(config.eve_settings_dir.clone());
    let main = config.main_character.clone();
    let follow = region.is_none();
    let region = match region {
        Some(name) => find_region(name).ok_or_else(|| anyhow!("no region named {name:?}"))?,
        None => find_region(DEFAULT_REGION).ok_or_else(|| anyhow!("no {DEFAULT_REGION}"))?,
    };
    let font = match fonts::load() {
        Ok(font) => Some(font),
        Err(e) => {
            eprintln!("Map: EVE's font not found ({e}); using the system font");
            None
        }
    };

    gpui_platform::application().run(move |cx: &mut App| {
        let family: gpui::SharedString = match font {
            Some(font) => {
                let files = font.files.into_iter().map(Cow::Owned).collect();
                match cx.text_system().add_fonts(files) {
                    Ok(()) => font.family.into(),
                    Err(e) => {
                        eprintln!("Map: couldn't load EVE's font ({e}); using the system font");
                        ".SystemUIFont".into()
                    }
                }
            }
            None => ".SystemUIFont".into(),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.0), px(900.0)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("Dopamisk map".into()),
                ..Default::default()
            }),
            app_id: Some("dopamisk-map".into()),
            window_min_size: Some(size(px(480.0), px(360.0))),
            ..Default::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                let mut view = view::MapView::new(data, region, family, main, follow, cx);
                window.focus(view.focus_handle(), cx);
                // Positions now (the map opens where the main is), then
                // whenever the logs change.
                if let Some((version, positions)) = pilots.changed_since(0) {
                    view.seen = version;
                    view.set_positions(positions, cx);
                }
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(REFRESH).await;
                    let updated = this.update(cx, |view, cx| {
                        if let Some((version, positions)) = pilots.changed_since(view.seen) {
                            view.seen = version;
                            view.set_positions(positions, cx);
                        }
                    });
                    if updated.is_err() {
                        break;
                    }
                })
                .detach();
                view
            })
        });
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                eprintln!("Map: couldn't open the window: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
    Ok(())
}
