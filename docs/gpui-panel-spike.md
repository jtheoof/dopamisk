# Spike: the config panel on gpui

Can gpui plus a widget library carry Dopamisk's config panel, so iced
can go? The region map (`feat/gpui-map`) showed gpui draws a canvas
well, but it had no forms, and forms are most of the panel. This spike
rebuilds the panel's Sync tab, its largest form, on gpui 0.3 with GPUI
Kit's widgets (gpui-component 1.0), next to the iced one, and compares
the two. Done on 2026-12-17, on the `spike/gpui-panel` branch.

> Since then the spike's code became the config panel (`src/panel/`,
> see [gpui-panel.md](gpui-panel.md)), and `src/panel_gpui/` and the
> iced panel are gone. This page is kept as the record of the
> evaluation.

## Verdict

**Go, with conditions.** gpui and GPUI Kit carry the Sync tab: every
interaction works, keyboard focus and tab order work out of the box,
and the panel gets an accessibility tree that iced doesn't have. The
cost is about 1.8 times the view code, a retained-state style that
needs care, 27 s more build time and 15.5 MB more (stripped) binary than
the map, and two crates pinned to each other's exact versions.

Before the rewrite starts, do these first:

1. Try a real mouse on KDE and GNOME. The mouse was tested on X11 and
   by hand on Hyprland (see Platforms). Windows is best effort, by the
   maintainer's decision: it must keep building in CI, but it doesn't
   hold up the rewrite.
2. Try a real IME (fcitx5 on Wayland, the Windows IME). It couldn't be
   tested here.
3. Settle the pattern for widget state (see Pain points, 1) and write
   it down once, before ten tabs each do it their own way.

If one of these fails badly, the fallback is to stay on iced: the
refactor made for this spike (`sync_model`) helps either way.

## What was built

- `src/sync_model.rs` (commit "refactor(sync): move the Sync tab's
  state and logic out of iced"): the tab's state, its messages, the
  Detect and sync-after-stop state machines and the target grouping,
  with no UI toolkit. File work (scans, plans, Apply, Undo, Restore,
  sync after stop) comes back from `update()` as a `Job`, whose result
  goes to `finish()`. iced runs the jobs inline as before; gpui runs
  them on its background executor. Worth keeping whatever is decided.
- `src/panel_gpui/` (`--features panel-gpui`, `dopamisk panel-gpui`):
  the Sync tab alone in its own window and process, like the map, with
  the map's Rift colours and EVE Sans Neue (now shared from
  `map::colors` and `map::fonts`).

Every `SyncMsg` is wired: the settings folder input (Enter to apply,
Auto, Rescan), target checkboxes with All and None, the What radios,
the three toggles, Preview, Apply, Undo, Stop EVE clients, graphics
From and To pickers with their Preview, Apply and Undo, the Keep
stepper, the backup picker with Restore and Undo, account names,
profiles, adding and unassigning characters, mapping and removing
accounts, Detect (start, cancel, name, save), and the client poll
every second.

## Widgets

From GPUI Kit (gpui-component 1.0):

- `Input` (folder, account names, Detect's name)
- `Checkbox` (targets)
- `RadioGroup` and `Radio` (What)
- `Switch` (the three toggles, where iced uses checkboxes)
- `Select` (graphics From and To, account profile, add character,
  backup to restore), over a `Vec<String>` or a `Vec<BackupChoice>`
  once `BackupChoice` implements `SelectItem` (8 lines)
- `NumberInput` with its − and + buttons (Keep)
- `Button`, `Spinner` (while a job runs), the overlay scrollbar
  (`overflow_y_scrollbar`), `Root` (focus, Tab and Shift+Tab, popups),
  `h_flex` and `v_flex`, and the theme

From gpui itself: `div` layout and `uniform_list`, a virtual list for
the graphics diff (only the rows in view are laid out).

Built for the spike, all small:

- section titles, captions and coloured lines (a few `div` helpers)
- `Pick`, a Select plus the items it was last given, so items are only
  replaced when they change (replacing them closes an open menu)
- the code that keeps the widgets' own state in line with the model
  (`sync_widgets`, see Pain points, 1)

Nothing the tab needs was missing from the library.

## Lines of code

| | iced | gpui |
|---|---:|---:|
| View (lines, with comments) | 613 | 1,099 + 69 (window) |
| View (code lines only) | 570 | 1,023 + 60 |
| Shared model, `sync_model.rs` | 1,158 | same |

The iced tab was 1,387 lines before the refactor. The gpui view is
about 1.8 times the iced one. Where the difference goes:

- about 220 lines keep widget state in step with the model: one
  `Entity` per input and select (a set per account), a subscription
  for each, and copying values both ways. iced has none of this: its
  widgets take the value on every frame.
- `cx.listener(...)`, `window` and `cx` on every handler, and builder
  chains that rustfmt puts one call per line.

## Keyboard, focus and text

Tested on Wayland and X11 (Xwayland), each in a headless sway.

- Tab and Shift+Tab: worked without any code. The order follows the
  layout: Folder, Rescan, All, None, each target checkbox, the What
  group, the three switches, Preview, the graphics pickers and so on.
  Disabled buttons (Auto, Apply) are skipped. Every control shows a
  focus ring.
- Space and Enter press the focused button or checkbox. Enter in the
  folder input applies it. Arrows and Enter pick in an open Select.
  Up and Down step the Keep input.
- One rough edge: a button that turns disabled while focused (Auto after
  pressing it) keeps the focus ring.
- Text input: typing, Ctrl+A, Backspace, and non-ASCII text (`é ü 漢字
  🚀`, through a Wayland virtual keyboard) worked, CJK and emoji drawn
  with fallback fonts. On X11 the `é` sent by xdotool didn't arrive;
  that is likely xdotool's keymap trick on Xwayland rather than gpui,
  but it isn't proven.
- IME: not tested (no IME framework could run in the test session).
  gpui implements text-input-v3 on Wayland, XIM on X11 and the IMM
  messages on Windows, and Zed's users type CJK through them, but
  Dopamisk's users haven't.

## Accessibility

gpui 0.3 has AccessKit built in (AT-SPI on Linux through
accesskit_unix, UI Automation on Windows through accesskit_windows),
and GPUI Kit gives its widgets roles, names and states. With
accessibility on (`org.a11y.Status.IsEnabled`, in a private D-Bus
session), the tab's AT-SPI tree read as:

```
application: 'dopamisk'
  frame: 'Dopamisk Sync (gpui spike)'
    entry: 'found automatically'
    button: 'Auto' (not focusable: disabled)
    button: 'Rescan'
    button: 'All'
    button: 'None'
    check box: 'Character One' (checked)
    ...
    panel
      radio button: 'Both' (checked)
      radio button: 'Character only'
      radio button: 'Account only'
    toggle button: 'Copy everything, even what belongs to ...'
    ...
```

The input is named by its placeholder, not by the "Folder" label next
to it: labels would need `aria_label` on each input. iced 0.14 has no
accessibility at all.

## Platforms

- **Wayland** (headless sway, wlroots): runs, renders, keyboard
  complete (see above). The headless seat has no pointer, so the mouse
  was tried by hand on Hyprland instead: it works, with one gap below
  (the hand cursor). Not tried on KDE or GNOME.
- **X11** (Xwayland in the same sway): runs; mouse and keyboard tested
  through every interaction listed above. With xdotool the first click
  after the pointer arrives is sometimes lost; hovering first fixed it.
  To check with a real mouse.
- **Windows**: not built. `scripts/check.sh` skips Windows clippy here
  (no cargo-xwin), and gpui needs a native Windows build for its
  shaders anyway (fxc.exe, as for the map). GPUI Kit is used in
  production on Windows (Longbridge Pro), and gpui has per-monitor DPI,
  IME and UI Automation code for Windows, but none of it was run here.
  Windows is best effort for Dopamisk: CI keeps it building, nothing
  more.
- Long work runs off the UI thread: Preview, Apply, Undo, Restore and
  rescans run on gpui's background executor, with a spinner and the
  buttons that start jobs disabled meanwhile. Scans of the real-sized
  settings copy finished too fast to see the spinner.
- Lists scroll: the window scrolls with an overlay scrollbar, the plan
  scrolls in its own box, and the graphics diff is a virtual list that
  scrolls with the wheel (no scrollbar drawn: plain `uniform_list`).

## Build time and binary size

Release builds, from clean, on this machine (16 threads), compared with
the map-only build:

| | map | panel-gpui (map + GPUI Kit) | difference |
|---|---:|---:|---:|
| Clean release build | 2 min 16 s | 2 min 43 s | +27 s (+20 %) |
| Binary (release profile as is) | 76.5 MB | 98.7 MB | +22.2 MB |
| Binary (stripped) | 56.5 MB | 72.0 MB | +15.5 MB |
| Incremental debug build, one view file touched | 3.7 s | 4.5 s | +0.8 s |

GPUI Kit adds 66 crates to the map's build (594 to 660, from
`cargo tree`). The 15.5 MB is close to the "+14 MB" already accepted
for the map, so the panel on gpui about doubles that. Once iced goes,
its share of the binary goes too (not measured here). The map build
shared the machine with an 11-second debug build, so its time is a
little high.

## Pain points

1. **Widgets keep their own state.** `Input`, `Select` and
   `NumberInput` are entities with their own value, so the model and
   the widget have to be kept in step both ways: subscribe to the
   widget's events to update the model, and write the model's value
   back into the widget when the model changes (after a rescan, an
   Undo, a Detect). Each write has to be guarded, or it moves the
   cursor while the user types or closes an open menu. Per-account rows
   need a map of entities created and dropped as accounts come and go.
   This is the biggest change from iced, where a widget is rebuilt from
   the model on every frame, and the most likely source of bugs in a
   full rewrite.
2. **Silent failures.** Without registering GPUI Kit's assets
   (`with_assets(gpui_kit_assets::Assets)`), check marks, chevrons and
   the spinner just draw blank, with no warning. `.w(px(..))` on a
   `Select` or `NumberInput` didn't limit its width; wrapping it in a
   sized `div` did.
3. **NumberInput's own stepping doesn't emit a change event.** Its − and
   + edit the text "silently", so the model only heard about it on
   blur. The fix is to turn its stepping off (`set_step(None)`) and
   handle `NumberInputEvent::Step`.
4. **Lockstep versions.** gpui-component 1.0 pins gpui `=0.3.0`. A gpui
   upgrade waits for a GPUI Kit release, and vice versa.
5. **Big API surface.** The text input alone is a 16,000-line state
   type in gpui-base; the docs are on gpui-kit.com and in the sources.
   Getting each widget right meant reading its source.
6. **No hand cursor on controls.** Buttons, checkboxes, radios,
   switches and selects show the arrow (inputs do show the I-beam).
   GPUI Kit follows the desktop convention: its `Button` sets
   `cursor_default()` itself, after anything the caller sets, so the
   app can't change it; the other controls set no cursor, so a wrapping
   `div().cursor_pointer()` would do. iced's buttons show the hand.
   Changing buttons needs a patched GPUI Kit or our own button. Left
   as is for the spike.
7. What went better than expected: it compiled almost first time
   (two type errors), `cx.spawn_in` and `background_spawn` made the
   off-thread jobs short to write, and focus, tab order and
   accessibility came with the widgets.

## Limits of the spike

- Saving: the spike re-reads `config.toml` and `eve_accounts.toml`
  before each change and writes back only what the Sync tab owns, so
  edits made meanwhile in the iced panel survive. Two panels writing in
  the same instant can still lose one edit (the files aren't written
  atomically); a rewrite has one panel, so this goes away.
- The window won't close while Apply, Undo or Restore runs, so they
  can't stop mid-write. Ending the process another way still can, as
  with the iced panel.

## How it was tested

Nothing touched the real EVE settings, Dopamisk config or backups:

- The settings folder and game logs were copied into a fake home in a
  temporary folder. The panel ran with `HOME`, `DOPAMISK_CONFIG_DIR`
  (a copy of config.toml and eve_accounts.toml), `DOPAMISK_RUNTIME_DIR`
  and `DOPAMISK_SOCKET_PATH` pointing there, so the automatic folder
  search, the backups (`~/.local/state`) and Stop EVE clients could
  only reach the copies.
- It ran in its own PID namespace (`unshare -rpf --mount-proc`), so the
  real EVE clients didn't count as running. A copy of `sleep` named
  `exefile.exe` stood in for a client, for the Apply gate and Detect.
- Checksums of every file in the real settings folders were taken
  before and after: unchanged.
- The windows ran in a headless sway (its own Wayland display and
  Xwayland), driven by wtype (keyboard) and xdotool (X11 mouse and
  keyboard), checked with screenshots.
- The iced panel was run the same way after the refactor (Sync tab,
  Preview, Apply, Undo) to check it still works.
