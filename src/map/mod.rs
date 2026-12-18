//! The region map (`dopamisk map`), a proof of concept on gpui, built
//! with the `map` feature. It runs in its own process, so it can be
//! opened and closed without the panel.

#[allow(dead_code)] // until the map is a window of the panel
pub mod chart;
#[allow(dead_code)] // until the map is a window of the panel
pub mod colors;
#[allow(dead_code)] // until the map is a window of the panel
pub mod intel;
#[allow(dead_code)] // until the map is a window of the panel
pub mod jump_range;
pub mod region;
#[allow(dead_code)] // until the map is a window of the panel
pub mod search;
#[allow(dead_code)] // until the map is a window of the panel
pub mod status;
mod view;

use crate::config::Config;
use crate::eve_data::universe::Space;
use crate::intel::positions::Pilots;
use crate::ui_font;
use anyhow::{anyhow, Result};
use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::time::Duration;

/// How often the window checks for new positions.
const REFRESH: Duration = Duration::from_millis(500);

/// Shown when no region is asked for and no character is logged in.
const DEFAULT_REGION: &str = "The Forge";

/// Open the map window and run until it's closed. `region` is a region
/// name to open on (any case); without one the map opens where the main
/// character is, and follows them.
pub fn run(config: &Config, region: Option<&str>) -> Result<()> {
    let data = crate::eve_data::universe();
    let find_region = |name: &str| {
        data.regions
            .iter()
            .find(|r| r.space() == Space::Known && r.name.eq_ignore_ascii_case(name))
            .map(|r| r.id)
    };
    let pilots = Pilots::start(config.eve_settings_dir.clone());
    let main = config.main_character.clone();
    let follow = region.is_none();
    let region = match region {
        Some(name) => find_region(name).ok_or_else(|| anyhow!("no region named {name:?}"))?,
        None => find_region(DEFAULT_REGION).ok_or_else(|| anyhow!("no {DEFAULT_REGION}"))?,
    };
    let font = ui_font::load_or_log("Map");
    gpui_platform::application().run(move |cx: &mut App| {
        let family = ui_font::register(font, "Map", cx);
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
