//! The region map (`dopamisk map`), a proof of concept on gpui, built
//! with the `map` feature. It runs in its own process: gpui and the
//! panel's iced each want the main thread.

pub mod data;
pub mod fonts;
pub mod region;
mod view;

use anyhow::{anyhow, Result};
use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::borrow::Cow;
use std::rc::Rc;

/// Shown when no region is asked for.
const DEFAULT_REGION: &str = "The Forge";

/// Open the map window and run until it's closed. `region` is a region
/// name to open on (any case).
pub fn run(region: Option<&str>) -> Result<()> {
    let data = Rc::new(data::MapData::load().map_err(|e| anyhow!(e))?);
    let wanted = region.unwrap_or(DEFAULT_REGION);
    let region = data
        .regions
        .iter()
        .find(|r| r.name.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| anyhow!("no region named {wanted:?}"))?
        .id;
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
                let view = view::MapView::new(data, region, family, cx);
                window.focus(view.focus_handle(), cx);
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
