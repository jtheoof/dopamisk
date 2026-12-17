//! Spike: the config panel's Sync tab on gpui, with GPUI Kit's widgets
//! (gpui-component), built with the `panel-gpui` feature and run with
//! `dopamisk panel-gpui`. It answers whether gpui can carry the config
//! panel so iced can go; see docs/gpui-panel-spike.md. The state and
//! logic are `crate::sync_model`'s, shared with the iced tab.

mod view;

use crate::config::Config;
use crate::map::{colors, fonts};
use anyhow::Result;
use gpui::{prelude::*, px, rgb, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use gpui_component::{Root, Theme, ThemeMode};

/// Open the Sync tab in its own window and run until it's closed.
pub fn run(config: Config) -> Result<()> {
    let font = fonts::load_or_log("Panel");
    let app = gpui_platform::application().with_assets(gpui_kit_assets::Assets);
    app.run(move |cx: &mut App| {
        gpui_component::init(cx);
        let family = fonts::register(font, "Panel", cx);
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::update(cx, |theme| {
            theme.font_family = family;
            let c = &mut theme.colors;
            c.background = rgb(colors::BACKGROUND).into();
            c.foreground = rgb(colors::TEXT).into();
            c.muted_foreground = rgb(colors::DIM).into();
            c.border = rgb(colors::BORDER).into();
            c.input = rgb(colors::OUTLINE).into();
            c.popover = rgb(colors::BAR).into();
            c.button = rgb(colors::BAR).into();
            c.button_hover = rgb(colors::BORDER).into();
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(980.0), px(900.0)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("Dopamisk Sync (gpui spike)".into()),
                ..Default::default()
            }),
            app_id: Some("dopamisk-panel-gpui".into()),
            window_min_size: Some(size(px(560.0), px(400.0))),
            ..Default::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| view::SyncView::new(config, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                eprintln!("Panel: couldn't open the window: {e}");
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
