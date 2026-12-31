//! Small windows over the game, on layer-shell (wlr-layer-shell), as the
//! previews: Hyprland, Sway and KDE Plasma have it, GNOME and X11 don't.
//!
//! - [`Screens`]: whether layer-shell works here, and the screens by
//!   connector name, kept up to date as they come and go. Built once, by
//!   [`init`]; [`screens`] is the entity to read and observe.
//! - [`display`]: a screen's id in gpui, to open a window on it.
//! - [`options`]: what to open such a window with, and [`options_at`] at a
//!   place on the desktop.
//!
//! What to know of them:
//!
//! - A layer window stays on the screen it was opened on. When that screen
//!   goes, the compositor closes the window and gpui drops it, as if the
//!   user had closed it (`cx.on_window_closed`): open another one once
//!   `Screens` says what's left.
//! - Sizes and margins are in logical pixels, and gpui follows the
//!   screen's scale, fractional too, by itself. `Bounds` of gpui's displays
//!   aren't logical under a fractional scale: don't compute from them.
//! - They never take the keyboard (`KeyboardInteractivity::None`). Hyprland
//!   gives it to an on-demand one as soon as the pointer is over it, so the
//!   game would lose it without a click. Clicks and hover work all the same,
//!   but `window.is_window_active()` is never true: draw with the tokens
//!   accordingly.
//! - Don't wrap the view in GPUI Kit's `Root`: it would draw a window's
//!   shadow round it.
//! - Where the window is see-through, clicks still land on it:
//!   `window.set_input_region` says where they don't.

use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{
    canvas, point, prelude::*, px, AnyWindowHandle, App, Bounds, Context, DisplayId, Edges, Entity,
    Global, Pixels, Size, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};

use crate::config::OutputChoice;
use crate::panel::theme::size;
use crate::preview_layout::{Monitor, Rect};

/// What the compositor said, asked on a connection of our own: gpui
/// doesn't give the screens' names.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    layer_shell: bool,
    /// Left to right, then top to bottom.
    screens: Vec<OutputChoice>,
    /// Where each is and how big, with its scale and the way it's turned.
    rects: Vec<Rect>,
}

/// Whether layer-shell works here, and the screens connected.
pub struct Screens {
    found: Option<Found>,
    /// The last time they were asked for, to drop older answers.
    asked: u32,
    _changes: gpui::Subscription,
}

impl Screens {
    fn new(cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let mut screens = Screens {
            found: None,
            asked: 0,
            _changes: cx.observe_displays(move |_, cx| {
                let _ = this.update(cx, |s, cx| s.ask(cx));
            }),
        };
        screens.ask(cx);
        screens
    }

    /// Whether windows can be laid over the game here. `None` until the
    /// compositor answered, a moment after Dopamisk starts.
    pub fn supported(&self) -> Option<bool> {
        self.found.as_ref().map(|f| f.layer_shell)
    }

    /// The screens connected, left to right.
    pub fn choices(&self) -> &[OutputChoice] {
        self.found.as_ref().map_or(&[], |f| &f.screens)
    }

    /// Where to open a window meant for the screen `chosen`: on it, or on
    /// the first one while it isn't connected or none is chosen.
    pub fn pick(&self, chosen: Option<&str>) -> Option<&OutputChoice> {
        pick(self.choices(), chosen)
    }

    /// Where the screen `name` is and how big. gpui's own measure is wrong for
    /// one that's turned, or whose scale isn't whole.
    pub fn rect(&self, name: &str) -> Option<Rect> {
        let found = self.found.as_ref()?;
        let i = found.screens.iter().position(|s| s.name == name)?;
        found.rects.get(i).copied()
    }

    /// How high the screen `name` is.
    pub fn height(&self, name: &str) -> Option<Pixels> {
        self.rect(name).map(|rect| px(rect.h as f32))
    }

    /// The screens with their place on the desktop, left to right.
    pub fn monitors(&self) -> Vec<Monitor> {
        let Some(found) = &self.found else {
            return Vec::new();
        };
        (found.screens.iter().zip(&found.rects))
            .map(|(s, rect)| Monitor {
                name: s.name.clone(),
                rect: *rect,
            })
            .collect()
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        self.asked = self.asked.wrapping_add(1);
        let asked = self.asked;
        // gpui may run on X11 in a Wayland session.
        let wayland = cx.compositor_name() == "Wayland";
        let answer = cx.background_spawn(async move {
            if !wayland {
                return Found::default();
            }
            probe::ask().unwrap_or_else(|e| {
                eprintln!("Panel: couldn't ask for the screens: {e:#}");
                Found::default()
            })
        });
        cx.spawn(async move |this, cx| {
            let found = answer.await;
            let _ = this.update(cx, |s, cx| {
                if s.asked == asked && s.found.as_ref() != Some(&found) {
                    s.found = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

fn pick<'a>(screens: &'a [OutputChoice], chosen: Option<&str>) -> Option<&'a OutputChoice> {
    let on = |s: &&OutputChoice| Some(s.name.as_str()) == chosen;
    screens.iter().find(on).or(screens.first())
}

struct Shared(Entity<Screens>);

impl Global for Shared {}

/// Ask for the screens, once, when the panel starts.
pub fn init(cx: &mut App) {
    let screens = cx.new(Screens::new);
    cx.set_global(Shared(screens));
}

/// The screens, to read and observe.
pub fn screens(cx: &App) -> Entity<Screens> {
    cx.global::<Shared>().0.clone()
}

/// A screen's id in gpui, by its connector name ("DP-1"). `None` when it
/// isn't connected.
pub fn display(name: &str, cx: &App) -> Option<DisplayId> {
    let wanted = uuid_of(name);
    cx.displays()
        .iter()
        .find(|d| d.uuid().is_ok_and(|id| id == wanted))
        .map(|d| d.id())
}

/// gpui's id for a screen of that name: the only trace of the name it
/// gives.
fn uuid_of(name: &str) -> uuid::Uuid {
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_DNS, name.as_bytes())
}

/// Options for a window over everything on a screen, the full screen game
/// included, that takes no room from other windows and never takes the
/// keyboard. `anchor` is the edges it's held to, `margin` how far from
/// them; anchored to two opposite edges with a size of zero between them,
/// it's as long as the screen. `namespace` is its name for the compositor's
/// rules.
pub fn options(
    namespace: &str,
    screen: DisplayId,
    anchor: Anchor,
    size: Size<Pixels>,
    margin: Edges<Pixels>,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(Pixels::ZERO, Pixels::ZERO),
            size,
        })),
        titlebar: None,
        focus: false,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: namespace.into(),
            // As the previews: the top layer is under full screen windows.
            layer: Layer::Overlay,
            anchor,
            // Other windows keep their place and size, and it keeps clear
            // of the bars that reserve theirs.
            exclusive_zone: None,
            exclusive_edge: None,
            margin: Some((margin.top, margin.right, margin.bottom, margin.left)),
            keyboard_interactivity: KeyboardInteractivity::None,
        }),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(screen),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("dopamisk".into()),
        ..Default::default()
    }
}

/// A window at `rect`, on the desktop, of the monitor `on`, that takes
/// neither the keyboard nor room.
pub fn options_at(on: &Monitor, rect: Rect, cx: &App) -> Option<WindowOptions> {
    let long = |n: i32| px(n as f32);
    let margin = Edges {
        top: long(rect.y - on.rect.y),
        left: long(rect.x - on.rect.x),
        ..Edges::default()
    };
    let mut options = options(
        "dopamisk-alert",
        display(&on.name, cx)?,
        Anchor::TOP | Anchor::LEFT,
        gpui::size(long(rect.w), long(rect.h)),
        margin,
    );
    if let WindowKind::LayerShell(layer) = &mut options.kind {
        // Where it was put, also over a bar: as the previews.
        layer.exclusive_zone = Some(-size::LINE);
    }
    Some(options)
}

/// Close one.
pub fn remove(window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    });
}

/// Where the window has the pointer: elsewhere, clicks go to what's under it.
pub fn take_clicks(on: Option<Bounds<Pixels>>) -> impl IntoElement {
    canvas(
        move |_, window, _| window.set_input_region(Some(on.as_slice())),
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

/// Asking the compositor, on a connection of its own that's closed after.
mod probe {
    use anyhow::{Context as _, Result};
    use smithay_client_toolkit::output::{OutputHandler, OutputState};
    use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
    use smithay_client_toolkit::{delegate_output, delegate_registry, registry_handlers};
    use wayland_client::globals::registry_queue_init;
    use wayland_client::protocol::wl_output::WlOutput;
    use wayland_client::{Connection, QueueHandle};

    use super::Found;
    use crate::preview_layout::Rect;
    use crate::preview_wayland::output_choice;

    struct Probe {
        registry: RegistryState,
        outputs: OutputState,
    }

    pub fn ask() -> Result<Found> {
        let conn = Connection::connect_to_env().context("connect to the Wayland display")?;
        let (globals, mut queue) = registry_queue_init::<Probe>(&conn).context("registry init")?;
        let qh = queue.handle();
        let layer_shell = (globals.contents())
            .with_list(|all| all.iter().any(|g| g.interface == "zwlr_layer_shell_v1"));
        let mut probe = Probe {
            registry: RegistryState::new(&globals),
            outputs: OutputState::new(&globals, &qh),
        };
        // The first brings the outputs, the second their logical size.
        queue.roundtrip(&mut probe)?;
        queue.roundtrip(&mut probe)?;
        let mut screens: Vec<_> = (probe.outputs.outputs())
            .filter_map(|o| {
                let info = probe.outputs.info(&o)?;
                let (at, size) = (info.logical_position?, info.logical_size?);
                Some((at, size, output_choice(&info.name?, &info.model, size)))
            })
            .collect();
        screens.sort_by_key(|(at, ..)| *at);
        let rects = screens.iter().map(|s| Rect::new(s.0, s.1)).collect();
        Ok(Found {
            layer_shell,
            screens: screens.into_iter().map(|s| s.2).collect(),
            rects,
        })
    }

    impl OutputHandler for Probe {
        fn output_state(&mut self) -> &mut OutputState {
            &mut self.outputs
        }
        fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
        fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
        fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    }

    impl ProvidesRegistryState for Probe {
        fn registry(&mut self) -> &mut RegistryState {
            &mut self.registry
        }
        registry_handlers![OutputState];
    }

    delegate_output!(Probe);
    delegate_registry!(Probe);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str) -> OutputChoice {
        OutputChoice {
            name: name.into(),
            label: name.into(),
        }
    }

    #[test]
    fn the_first_screen_stands_in_for_one_not_connected() {
        let screens = [screen("DP-2"), screen("DP-1")];
        let name = |chosen| pick(&screens, chosen).map(|s| s.name.as_str());
        assert_eq!(name(Some("DP-1")), Some("DP-1"));
        assert_eq!(name(Some("HDMI-A-1")), Some("DP-2"));
        assert_eq!(name(None), Some("DP-2"));
        assert_eq!(pick(&[], Some("DP-1")), None);
    }
}
