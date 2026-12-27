<div align="center">
  <img src="assets/icon.svg" alt="Dopamisk logo: a pink and cream capsule marked with a crossed Z" width="160">
</div>

# Dopamisk

Your daily dose of ISK: a free EVE Online companion for Linux, Wayland first and X11 best effort. It does multiboxing today; skills, industry and market are planned.

## Features

- **Instant client cycling** with mouse buttons (forward/backward) or targeted switching (jump to client N)
- **Live previews** per EVE client — XComposite + XRender
- **List display mode** — compact roster window as an alternative to per-client previews
- **Windows** styled after the EVE client, in your main character's colour theme or one of your own, for character order, per-character jump shortcuts, preview sizing, and display mode
- **Daemon architecture** for near-zero-latency window switching
- **Auto-stack windows** to perfectly center multiple EVE clients
- **Preview layout** — arrange the previews on a drawing of your monitors, stack an account's characters on one place, and cycle in the order they're laid out
- **Mining** — a window with what was mined and what's in each hold, and a reminder to compress
- **Tackled alert** — who of your characters is scrambled or disrupted, by whom, and a message to paste for help
- **Drag-to-position with snap-to-dock** on previews and the client list; lockable layout for play
- **Multi-compositor support** — X11, KDE Plasma (Wayland), Sway, Hyprland, GNOME (Wayland; auto-stack excepted)
- **Minimize inactive clients** — optional, reduces resource usage when cycling away
- **Dock** — optional: the features as a bar of icons along an edge of a monitor, over the game (Hyprland, Sway, KDE Plasma)
- **System tray** — optional: closing its windows keeps Dopamisk running behind a tray icon (Open Main Window, Open Settings, Open Map, Hide Previews, Restack EVE Windows, Stop EVE Clients, Quit)
- **Settings sync** — copy a main character's EVE settings to its alts (keeping each alt's own ship and drone setup), and graphics between launcher settings profiles
- **Local threats** — watches every client's Local member list, even in the background, and [alerts](#alerts) you when a hostile pilot is in a character's system; the region is a box you drag over the member list (Wayland, notify-only)
- **Overview threats** — watches every client's overview, even in the background, and [alerts](#alerts) you when a new entry, ship or rat, shows up on the tabs you choose (the first one, e.g. Combat, by default); the region is a box you drag over the overview's tabs and list (Wayland, notify-only)
- **Alerts** — rules you write, such as "when any pilot is reported within 5 jumps of your characters, show a notification and play a sound": on intel, chat messages, being attacked, scrambled or decloaked, what EVE notifies you of, and more
- **Assets** — what all your characters have, and where, in one searchable list, with its value, how far it is, and a click to set a destination there

## Roadmap
- Skills, industry and market tools
- Comprehensive documentation
- More configuration options

## Platform Support

Dopamisk runs on Linux:

- **Wayland** is the main target: KDE Plasma, Sway, Hyprland and GNOME (see [Wayland Support & Known Limitations](#wayland-support--known-limitations)).
- **X11** is supported on a best-effort basis: it keeps working, but gets less testing.
- **Windows is not supported for now.** [v1.0.0](https://github.com/jtheoof/dopamisk/releases/tag/v1.0.0) is the last release with a Windows binary. Building and testing for Windows took a lot of time for a platform the maintainer doesn't use, so CI and releases are Linux only. The Windows code stays in the repository, unbuilt and untested, so support can come back if it's needed again.

## Quick Install

### One-Line Installer

Installs the binary from the latest [release](https://github.com/jtheoof/dopamisk/releases/latest).

```bash
curl -sSL https://raw.githubusercontent.com/jtheoof/dopamisk/master/install-github.sh | bash
```

Then restart your terminal and run:
```bash
dopamisk start    # Automatically runs in background
```

### From Source

```bash
git clone https://github.com/jtheoof/dopamisk
cd dopamisk
./install-local.sh
```

Then restart your terminal and run:
```bash
dopamisk start    # Automatically runs in background
```

## Usage

### Basic Commands

```bash
dopamisk start          # Start everything (daemon + previews + windows)
dopamisk stop           # Stop all Dopamisk processes
dopamisk restart        # Stop, then start everything again
dopamisk stack          # Restack EVE windows
dopamisk forward        # Cycle to next client
dopamisk backward       # Cycle to previous client
dopamisk 1              # Jump to client 1
dopamisk 2              # Jump to client 2
```

### Targeted Cycling

By default, `dopamisk 1`, `dopamisk 2`, etc. use window detection order. To define your own order, create `~/.config/dopamisk/characters.txt`:

```
Main Character
Alt One
Alt Two
```

Each line is a character name (without "EVE - " prefix). Line 1 = target 1, line 2 = target 2, etc. Bind these commands to hotkeys in your desktop environment for quick access.

### Mouse Bindings

**Native Support (Works on X11 & Wayland):**

Dopamisk has built-in mouse button detection that works universally across all display servers and compositors

**Quick Setup:**
1. Add your user to the `input` group:
   ```bash
   sudo usermod -a -G input $USER
   ```
2. **Log out and log back in** (required for group membership to take effect)
3. Start Dopamisk - mouse buttons work automatically!

**Configuration:**
Edit `~/.config/dopamisk/config.toml` to customize:
```toml
enable_mouse_buttons = true
forward_button = 276   # Button 9 (forward/side button)
backward_button = 275  # Button 8 (backward button)
mouse_device_name = "" # Optional takes priority over mouse_device_path, use evtest to find name of the device
mouse_device_path = "/dev/input/event3" # Optional and not created on first run, find the correct device with evtest
```
If using mouse_device_name the string must be na exact match, you can list your devices with evtest.

```
$ sudo evtest
...
/dev/input/event16:     Logitech PRO X
...
```
In `~/.config/dopamisk/config.toml` set

```
mouse_device_name = "Logitech PRO X"
```

Device is configuration priority order is:
1. Name
2. Path
3. Autodetect

**Common button codes:**
- `275` = BTN_EXTRA (button 8, backward)
- `276` = BTN_SIDE (button 9, forward)
- `277` = BTN_FORWARD
- `278` = BTN_BACK

**Find your button codes:**
```bash
sudo evtest  # Select your mouse, then click buttons to see their codes
```

**Troubleshooting:**
- Verify group membership: `groups | grep input`
- Check permissions: `ls -l /dev/input/event*`
- Disable if needed: `enable_mouse_buttons = false` in config

### Windows Open as You Left Them

Each window keeps its size, its tab, its filters, its order and its options, also after a restart. The search text isn't kept, and the map keeps its place and zoom only until Dopamisk stops. Where a window opens on the screen is up to your desktop.

### Back and Forward

`Alt+Left` and `Alt+Right` go back and forward in each of Dopamisk's windows: to the tab, form or system on the map where you were. So do the mouse's side buttons, unless they switch your clients, as they do to begin with: untick Cycle on Mouse Side Buttons under Shortcuts in the settings (`enable_mouse_buttons = false`) to go back and forward with them. Keys that you made a shortcut stay one.

### Keyboard Bindings

**Quick Setup:**
1. Add your user to the `input` group:
   ```bash
   sudo usermod -a -G input $USER
   ```
2. **Log out and log back in** (required for group membership to take effect)

**Configuration:**
Edit `~/.config/dopamisk/config.toml` to customize:
```toml
enable_keyboard_buttons = true
forward_key = 15        # TAB key
backward_key = 15       # TAB key
backward_modifier = 42  # held with backward_key, so Shift+Tab cycles backward
# forward_modifier = 56 # optional modifier for forward_key
hotkeys_eve_focus_only = true # keyboard hotkeys do nothing while another app has focus
# keyboard_device_path = "/dev/input/eventX" # optional; set it if keybinds don't work
```

**Common button codes:**
- `15` = KEY_TAB (TAB Key)
- `42` = LEFT_SHIFT, `29` = LEFT_CTRL, `56` = LEFT_ALT (the right-hand keys work too)

**Find your button codes:**
```bash
sudo evtest  # Select your keyboard, then click buttons to see their codes
```

**Troubleshooting:**
- Make sure you've enabled keyboard buttons: `enable_keyboard_buttons = true` in config
- Check for other device events, sometimes keyboards will have multiple events but only one is handling inputs
```bash
cat /proc/bus/input/devices | grep -B 5 "kbd" | grep -E "Name|Handlers"
sudo evtest /dev/input/eventX # Replace X with the correct event number i.e event11
```

### Windows & Previews

`dopamisk start` opens the **Main Window** and spawns one preview per running EVE client. The Main Window lists the features (Map, Intel, Intel Scanner, Mining, Assets), which open in windows of their own, then **Settings**, **About** and **Quit**. With the [dock](#dock) on, which has the same list, Dopamisk opens Settings instead; the Main Window is in its `⋮` menu. The first time, both open.

Settings has seven tabs: **Characters** (who is in the cycle order, per-character jump shortcuts, the main character, [EVE logins](#eve-logins)), **Display** (display mode, the preview layout, the cycle order, previews; on pages of their own the dock, the system tray and what's done at the start, and the theme), **Shortcuts** (the keys and mouse buttons for everything else), **Intel** (the intel channels, zKillboard, [websites that watch systems](docs/intel-sources.md), and where Local and the overview are in the EVE window, see below), **Alerts** ([what to be told about](#alerts)), **Mining** ([sites to mine](docs/mining-sources.md), for the map, and the [Hold Reminder](#mining)) and **EVE** (what EVE itself keeps for an account or a character, see [EVE's own settings](#eves-own-settings), and [settings sync](#settings-sync) between characters). Changes apply live and are saved on their own, but for those to EVE's own files on the **EVE** tab: they wait for **Save** there, or for **Apply** in Sync. The windows take the EVE colour theme of the character ticked **Main** (Photon without one). **Theme**, on the Display tab, has **Use In-Game Theme of**, for the colours of another character, also when they change in EVE, or gives them a theme of their own: one of EVE's eight presets, or custom ones, made of the same four colours as EVE's and pasted from its **Edit Theme** in one line. On Hyprland, the previews and the client list take such a theme too, unless `theme` in `config.toml` has one for them (`dopamisk`, `nord` or `nord-light`); with a character's in-game theme, they stay as they were.

Previews and the client list:
- **Left-click-drag** to reposition; edges snap to adjacent windows
- **Click without drag** on a preview to foreground that EVE client
- **Lock Positions** (Display tab) to freeze the layout during play
- **Preview Layout** (Display tab) draws your monitors with a tile for each preview. Drag a tile to move its preview at once; it snaps to the others and to the monitor, unless you hold Alt. Drop one on another character of the same account to stack them: EVE runs one of an account's characters at a time, so they can share a place. Drag a face out of the stack to give that character its own. To move several together, Ctrl+click them, drag a box around them, or press Ctrl+A. **Fit to Previews** zooms in on where they are, Ctrl+scroll (or − and +) zooms anywhere (then drag with the middle mouse button, or with Space held, to move the view), and **Undo** (Ctrl+Z) takes back a change. The tiles are live on Hyprland and Sway, and portraits elsewhere. Dragging a preview in the game moves its whole stack.
- **Cycle Order** (Display tab): **Follows the Layout** goes through the previews row by row, from left to right, a stack counting once; **Custom Order** is an order you drag yourself. If your order already differs from your layout when you update, it stays, as Custom Order. `dopamisk <N>` switches to the Nth character of the order, whether they share a place or not.
- **Mark Fleet Commanders** (Display tab), on by default, puts chevrons on the previews, and on the client list's rows, of your characters who command: one for a squad, two for a wing, three for the fleet. They're yellow as in EVE, or in the **Commander Colour** you choose. It needs an [EVE login](#eve-logins) for each character to mark. Until one of them allows it, the setting is greyed out. EVE tells of a change up to a minute late, and of a character who joins a fleet up to three.
- **Frame Rate** (Display tab, Wayland) sets how often previews refresh: 20 fps by default, up to your fastest monitor's refresh rate. A preview never refreshes faster than its client draws, and a higher rate can make background clients draw more. `DOPAMISK_PREVIEW_FPS` overrides it. X11 previews follow the client by themselves.

With **Keep Running in the Tray** on (Display tab → System Tray), closing the last window leaves Dopamisk running behind a tray icon; click the icon for the Main Window (Settings, with the dock on), or right-click it for its menu: **Open Main Window** (without the dock), **Open Settings**, **Open Map**, **Hide Previews** (or **Show Previews**), **Restack EVE Windows**, **Stop EVE Clients** and **Quit**. **Start Hidden in the Tray** opens no window at launch, which suits autostart. On Linux the icon needs a StatusNotifierItem tray: KDE Plasma, waybar's `tray` module (Hyprland, Sway), or GNOME with the AppIndicator extension. Without one, closing the last window quits, unless the dock (below) is on.

When it starts, Dopamisk asks GitHub whether there's a newer version. Untick **Check for New Versions** (Display tab → Dock, Tray, Startup) and it never asks.

**Reopen Windows** (Display tab → Dock, Tray, Startup), on until you turn it off, opens the windows at the start that were open when Dopamisk stopped, however it stopped. On Hyprland (0.57 or later) each is on the workspace and monitor it was on, floating ones at their place and size, and the focus stays where it is; on Sway only the focus does. `dopamisk restart` keeps every window in its very place on both, tiled ones too. With **Start Hidden in the Tray**, only `dopamisk restart` opens them.

#### EVE logins

Some things only a character can see. To use them, log in with EVE on the **Characters** tab, under **EVE Login**: your browser opens EVE's own login page, where you choose the character, once for each. Dopamisk never sees your password. **More Details** there lists all that EVE is asked to allow, and what for. Dopamisk works without any login, too, apart from what needs one:

- **Alerts** [only near undocked characters](#alerts): Dopamisk asks EVE whether a character is docked (the scope `esi-location.read_location.v1`). The **Intel** tab asks the same, while it's open, about characters whose overview shows no tab, to say when that's only because they're docked.
- [Assets](#assets) and [Drone Groups](#eves-own-settings): what the character has (`esi-assets.read_assets.v1`), the names of the structures it's in (`esi-universe.read_structures.v1`, also for those in EVE's notifications), and setting a destination there or from the [map](#map) (`esi-ui.write_waypoint.v1`). The last is the only thing that Dopamisk changes in the game, and only when you click it.
- The [map's](#map) icons for home stations and jump clones: where they are (`esi-clones.read_clones.v1`). EVE's answer has the implants in them, too, which Dopamisk doesn't keep on disk.
- The structures in a system's menu on the [map](#map): EVE's search, for the system's name (`esi-search.search_structures.v1`), as each of your characters that allows it. It answers with numbers alone, so EVE is then asked for the name, the system and the type of each (`esi-universe.read_structures.v1`). The answers are kept on disk (see below).
- **Alerts** and [Intel](#intel) on [what EVE notifies you of](#eves-notifications), such as a structure under attack: all of the character's notifications, those about applications, bills and insurance too (`esi-characters.read_notifications.v1`).
- [Telling friends from hostiles](#friends-and-hostiles) by your contacts, too: those, with their standings, of the character (`esi-characters.read_contacts.v1`), its corporation (`esi-corporations.read_contacts.v1`) and its alliance (`esi-alliances.read_contacts.v1`).
- The [mark on whoever commands](#windows--previews) in a fleet: the character's role in it (`esi-fleets.read_fleet.v1`), once a minute at most, only while its client runs and the previews or the client list are on. It's kept in memory only.
- Your ship, for the [Tackled](#alerts) alert, and for the holds in the [Mining](#mining) window and the [Hold Reminder](#mining), which need to know how much the ship's mining hold takes: what type of ship the character flies (`esi-location.read_ship_type.v1`), when somebody tackles it and once a minute while its client runs, only with that alert or the Hold Reminder on, or the Mining window open. It's kept in memory only, but for how much a hold that depends on skills took when it was full.

A login from before one of these was added goes on working for the rest: Dopamisk says where you need to log in again.

What's kept, and where:

- In your system's keyring (GNOME Keyring, KWallet or any other Secret Service), one entry per character: its name, what you allowed, and the refresh token that EVE gave Dopamisk (with those of your earlier logins, for **Log Out** to end them as well). They're under the service `dopamisk-eve-login`, and nowhere else: without a keyring, you can't log in.
- In memory, while Dopamisk runs: the tokens that last 20 minutes, and EVE's last answers, your contacts and EVE's notifications among them.
- In `~/.cache/dopamisk/assets/`, which only your user can read: what your characters have, and where (see [Assets](#assets)). In `~/.cache/dopamisk/clones/`, likewise: where their home stations and jump clones are. In `~/.cache/dopamisk/structures/`, likewise: the structures in the systems you looked at on the map, and in those where the character the map follows, or else your main, stayed while it was open; when EVE was last asked about each system, which of your characters found each structure, and which was told its name. A system is dropped about 60 days after EVE was last asked about it, and the oldest go beyond 200. **Log Out** deletes what's that character's from all three; taking the access back on EVE's site doesn't.

To take it back, press **Log Out**: the entry is removed, and EVE is told that the token doesn't count any more. You can also do it on EVE's site, under [Authorized Apps](https://developers.eveonline.com/authorized-apps); Dopamisk then asks you to log in again.

While a login waits, for five minutes at most, Dopamisk listens on port 17865 of your own computer (`localhost`) for the browser to come back. To use an EVE application of your own, [register one](https://developers.eveonline.com/applications) with all the scopes above, which may be more after an update, and the callback `http://localhost:17865/callback`, and put its client ID in `~/.config/dopamisk/client_id`. There's no client secret to give.

#### Dock

**Dock** (Display tab, off by default) adds a narrow bar of icons along the **Left** or **Right** edge of a monitor, like EVE's Neocom: one for each feature's window (Map, Intel, Intel Scanner, Mining, Assets), then one for Settings.

- Click an icon to open its window, to bring it to the front if it's open, or to close it if it already has the focus. If your focus follows the mouse, crossing the game on the way gives it the focus, so closing can take a second click. Open windows have a line at the edge of the screen, and an icon's name shows when the pointer is over it. [Intel](#intel)'s has a number on it for what's new from your alerts, or a dot for other news.
- Drag an icon along the dock to put the features in the order you like: the Main Window follows. A right click while you drag puts it back, and so does dropping it well away from the dock. Settings always stays last.
- Right-click the dock for **Lock Dock**, which keeps the icons from being dragged, **Dock on the Left** or **Right**, **Reset Order**, **Stop EVE Clients**, and **Quit**, which stops all of Dopamisk: the dock, the previews and the shortcuts too.
- **Keep Other Windows Clear of It** (on by default) makes tiled and maximized windows leave 48 px for the dock, EVE clients included. Turn it off and the dock lies over them, and nothing moves or changes size; it then also covers the side of an alert's notification on the same edge, unless the alerts' **Distance from the Side** is at least 48 px.
- Full screen windows and previews never move for the dock: it lies over them, and over floating windows. On Sway, making room also shifts floating windows, stacked clients included, by a few pixels; their size stays the same. The dock never takes the keyboard.
- **Dock Monitor** picks the monitor. While that one isn't connected, the dock is on the first one from the left, and it goes back when the monitor does.
- While the dock is there, closing the last window doesn't quit: right-click the dock → **Quit**, use the tray's, or run `dopamisk stop`.
- With the keyboard, use the Main Window (Settings' `⋮` menu → **Open Main Window**): it has every entry, and **Alt+Up** and **Alt+Down** move a feature in it, and in the dock.

It needs Hyprland, Sway or KDE Plasma on Wayland. On GNOME and X11 there's only the Main Window. On Sway, windows can't show over a full screen one, so leave the game's full screen to see what you open on the same workspace.

```toml
[dock]
side = "right"     # "off" (default), "left" or "right"
monitor = "DP-1"   # optional: the first from the left without it
reserve = false    # lie over tiled and maximized windows (default: true, they make room)
locked = true      # icons can't be dragged (default: false)
order = ["intel", "map", "intel-scanner", "assets"]   # optional: features left out come last
```

#### EVE's own settings

**Settings > EVE** changes what EVE keeps in its files for each account or character, on these pages and in [Sync](#settings-sync):

- **Window Layout** draws a character's screen in the game with its windows. Drag one to move it, or its edges to resize it; it snaps to the others, unless you hold Alt. **All Windows** lists those that are closed or under others too. **Also Save To** gives the whole layout to other characters.
- **Overview** shows an account's overview with made-up ships, in its tabs and colours, blinking as in EVE unless you pause it. It follows the game: what you change there shows here within about a minute, as EVE saves it while it runs, and your changes here stay on top. Under it are the tabs of each overview window: drag one up, down or to another window, change its name, colour, filter and brackets, add one or remove it. EVE keeps 15 characters of a name, and bold takes 3 of them. A new overview window is made in EVE. **Filters** has the types that each filter shows, with signs like those EVE has for them and what's in them when you point at one, and the pilots it always or never shows; copy, rename, recolour or remove them there. **Colours** has what gives a ship its tag and its background: tick them, drag them into order, and pick their colour and whether they blink. While Sync copies your main's overview to other accounts, those aren't listed here: **Save** saves your changes and copies the overview to them, and nothing else, with one Undo for both. Without changes, **Sync Overview** is there if theirs differs. **Import From** shows another account's overview in the place of this one's, also of an account that Sync covers: look at it, change it further, and nothing is written until you save. The same menu has the overviews from before each change that Dopamisk made, from its backups. While one is shown, **Restore for All** gives every account its own overview from then back, and nothing else of its settings. While EVE runs, Save is **Save When Clients Close**: it waits for the last client to close, also with the window closed or Dopamisk restarted, puts your changes on top of what the game saved, and then does what Save does; it says so if a change can't be put there, as when its tab was removed in the game. **Cancel** stops the waiting and keeps your changes.
- **Drone Groups** has an account's drone groups, with the drones in the bay of one of its characters' ships: drag a drone to a group, or its name for all of them. Make, rename and remove groups, and star the favourite one for the ship. Which drones there are comes from the character's assets, so it needs an [EVE login](#eve-logins).
- **Confirmations** lists the dialogs that have "Don't show again", with a column for each account: tick those that it shouldn't see.

What you change waits for **Save**, and closing Settings asks about what isn't saved. Saving has to wait until every EVE client is closed, as EVE rewrites its files while it runs and when it exits. All settings profiles are backed up first, as for Sync, and **Undo** takes back the last save. **Always Show Ship Names**, under Window Layout, is saved for all accounts as soon as you click it.

To list your accounts and characters from the oldest on, Dopamisk asks ESI, EVE's public API, when each was created, by its ID. It asks once, without a login, and keeps the answers in `~/.cache/dopamisk/births.json`.

Dopamisk comes with the names of all that an overview can list. EVE adds some now and then, so when you open **Overview** it asks ESI for the list of them, at most once a day and without a login, and keeps what's new in `~/.cache/dopamisk/overview-groups.json`. Nothing of yours is sent.

#### Settings sync

Tick **Main** on a character in **Settings > Characters**, then use **Settings > EVE > Sync** to copy its settings to the other characters in the cycle list, those ticked on its left:

- **Character settings** (`core_char_<id>.dat`: windows, overview, UI layout) go to each character; **account settings** (`core_user_<id>.dat`: keybinds, general settings, overview presets) go to each account, shared by its characters.
- Each account runs with a **launcher settings profile** (a `settings_<profile>` folder with its own copy of both files and its own graphics). Accounts, their characters and profiles are listed under **Accounts**: EVE's files can't tell which account a character is on, so **Detect Account** watches one client session to find out (or add characters by hand). On the **EVE** tab you can also drag a character to its account, or right-click it (`Shift+F10`) for **Move to Account**.
- **What** has the settings in groups (window layout, chat channels, overview, keyboard shortcuts, sound and so on). Each character or account keeps its own of a group that isn't ticked. **Colour Theme** is each character's theme in EVE: a custom one is added to those the other accounts have.
- **Chat Channels** has the channels the main had open when its client last closed, and which character gets each: untick one to keep it on the main, or on some of the characters. It's closed on the others by the next sync. Local, Corp, Alliance and Fleet aren't listed, as EVE opens them by itself.
- **Each Character's Own**, under **What**, isn't ticked at first: it's what belongs to the character rather than to the layout, and each target keeps its own of the parts that aren't ticked: its ships' HUD module positions, weapon groups, drone groups, module auto-repeat and auto-reload (they hold item IDs of its own ships and modules), its default orbit, keep-at-range and warp-to distances, its inventory state ("new" item markers, expanded and last open containers), the selected tab of each chat, intel and inventory window stack, autopilot route, fleet to rejoin, read notifications and mail, cached asset and market values, industry jobs and tracked agency opportunities. The ship HUD options, overview, camera, d-scan and windows are synced. **Fix Overview Tags First** unescapes names EVE saved with escaped tags (`&lt;color=…&gt;` shown as text) in the main's own files.
- **Graphics Profiles** copies the graphics settings (the `device` section of `core_public__.yaml`) from one profile to another, e.g. full graphics for the main and a low-graphics profile for alts.

**Preview** shows every change before anything is written. With **Sync After Stop EVE Clients** ticked, **Stop EVE Clients**, in the tray's menu, the dock's or in Sync, syncs on its own once every client has closed, with the choices last made there and no preview, and reports the result in a desktop notification (Linux). **Apply Settings** and **Apply Graphics** are disabled while any EVE client runs (EVE rewrites its settings while it runs and when it exits). Before anything is written, the settings of every character and account in every profile, the main's included, are backed up under `~/.local/state/dopamisk/settings-backups/<time>/`. The newest 10 are kept; **Backups to Keep** sets how many (`backups` under `[sync]` in `config.toml`). **Undo** puts back the files the last Apply Settings or Apply Graphics changed. To go back further, pick a backup under **Backups** (listed by time, main character and what it was made before) and **Restore** it: every file it holds is put back as it was then, and files the sync right after it created are removed. The current files are backed up first, so **Undo** can take a restore back too. The settings are found in the Steam Proton prefix; another folder can be set there too.

#### Local threats

With an [In-Game Threat alert](#alerts) for Local, Dopamisk watches the Local member list of every EVE system you have a client in, about 3 times a second, also for clients in the background or on another workspace (not minimized ones). Clients in the same system see the same Local, so they take turns: one of them is captured each time. A system's count is the highest seen over the last 2 seconds, so blinking flags count even though they are too dim to see in their dark phase. It counts the hostile flags of EVE's default colortags: red, orange, yellow and teal (war targets, bad and terrible standing, criminals, suspects, retribution and kill rights, low security status, limited engagement). Neutral standing and no standing are grey at first, and a grey flag isn't counted: give them a colour in the overview settings to count neutrals. If an overview has other colours, the flags are told by those of the client's own account, or of all accounts if they're the same: list your accounts in [Settings > EVE > Sync](#settings-sync) if they aren't. The alert goes off when the count goes up: once per system when several clients share it (the system comes from the Local chat logs, so keep EVE's "Log chat to file" on), again when more threats show up, and separately for each system. A flag must look like one (a small square with straight edges and a white symbol), so the space or station behind the translucent Local window doesn't count. Each alert saves the frame with the most flags it saw, flags outlined, to `~/.local/state/dopamisk/scan/scan-local-<character>-<time>-alert.png` (and as captured, without the boxes, to `…-alert-raw.png`). `<time>` is the local time, as `2026-11-29T21-46-03`; scans are kept for 7 days. It only reads pixels: nothing is sent to the game.

**Set Region**, on the **Intel** tab (**Change Region** once there is one) and in the details of an alert that has none yet, opens a box over the focused EVE client: drag it (by its title strip or from inside) over the standing flags of the Local member list and resize it by its edges. While it is open it outlines the flags it counts and shows the count, so you can check it catches them, blinking ones included. **Apply Region** saves it; every client is then watched at the same place in its window (they share one layout, see Settings sync), scaled to its size. The Intel tab lists what each client sees, watched as long as the tab is open even without an alert, and says whether an alert is on for it. **Save Snapshot** saves every client's next frame to `~/.local/state/dopamisk/scan/scan-frame-<character>-<time>.png`, and the region with the counted flags boxed to `scan-local-<character>-<time>-snapshot.png` (also `dopamisk local-scan-snapshot`).

#### Overview threats

With an [In-Game Threat alert](#alerts) for the overview, Dopamisk watches the overview of every EVE client about once a second, also in the background or on another workspace (not minimized clients). Each client is captured, not one per system, because each may be on its own grid. It counts the overview's entries, ships or rats, whatever their colour tag: every row is a line of white text starting at the overview's left edge with its ship icon, so red, orange, purple or blinking rows all count, and the centred "Nothing Found" doesn't, even when something bright behind the window lights it up: the icon and distance at the left are drawn sharp, while a ship or structure seen through the window is mostly smooth. It only counts while a tab it alerts on is selected, which it tells from the light line under the selected tab's label: it looks for that line only at the height the tabs were set up at (see Tabs below), so a bright line further down the list is never taken for a tab, and which tab that is from where the line is across the strip. By default that is the first tab (Combat, in the default layout). On any other tab (Targets, Friendly) it waits, and when you come back the entries already there don't alert again. Each tab has its own count, so switching between two tabs that alert isn't news either. The alert goes off when a client lists more entries than it did over the last 30 seconds (one killed and another landing alerts; a row flickering doesn't). Clients of one system that see the same newcomer within a few seconds share one notification. Each alert saves the region with the most entries it saw, boxed, to `~/.local/state/dopamisk/scan/scan-grid-<character>-<time>-alert.png` (and without the boxes to `…-alert-raw.png`).

**Set Region** opens the box over the focused client: drag it from just left of the first tab's label to past the last tab you want to watch, and down to the bottom of the overview, with one of the tabs selected. While it is open the strip shows the selected tab and its count ("Combat: 5 entries", "Targets: no alert") and the box outlines the selected tab's line and each entry. Entries below the overview's visible rows aren't seen. **Save Snapshot** also saves the overview region, boxed, to `scan-grid-<character>-<time>-snapshot.png`. The region is `[grid_scan]` in config.toml, like `[local_scan]`.

**Tabs**: while the box is open its strip also counts the overview's tabs ("Combat: 0 entries · 3 tabs"), and **Apply Region** sets them up: the height of the selected tab's line in the box, and each tab's place and look (the label as the client draws it), whether an alert is on or not. With no tab selected in the box, as when the character is docked, nothing is saved over tabs that are set up. They then stay as they are until the region is applied again: change it after adding, moving or restyling tabs in the game, or when the overview moves. The tabs are listed under the region with their labels. Tick **Alert** on the tabs to watch (say Friendly, to try it with your own alts); with none ticked, the first one alerts. Dopamisk doesn't read the label's text, so the box next to it is the name its notifications use ("3 entries on Friendly in Jita"); untyped, it is "Tab 3", by place. Names and ticks are kept when the tabs are set up again, for the tabs that look the same. Each row says in which clients the tab is selected right now. When the tab over the line doesn't look as it did, the client's line in the list says the tabs changed, and it doesn't alert until they are set up again. The tabs are `[[grid_scan.tabs]]` in config.toml, and the line's height `tab_line` in `[grid_scan.region]`; the label pictures are kept in `~/.local/state/dopamisk/overview-tabs/`.

#### Who they are

**Look Up Who They Are**, under **Show a Notification** in an In-Game Threat alert and off until you tick it, says who that alert is about. The alert itself goes out at once, with the count. Then Dopamisk reads the pilots' names from the same pictures of the client, and on the overview their ships, and adds them to the alert's notification, as it does for intel: who they are, their worst tags, how dangerous they are and who they fly for, filled in as it's found out, those who just came first. [Intel](#intel) has them as well. On the overview the twelve entries at the top are read, and the rest are counted; when several clients alert at once, it's the overview of the one that lists the most. Dopamisk has to run with its windows, open or closed to the tray (`dopamisk start`): `dopamisk daemon` alone shows no names, nor do GNOME and X11, where alerts only send desktop notifications.

- **What leaves your computer**: the names read, which go to ESI, EVE's public API, once each; then, for the pilots it knows, their IDs, to ESI for who they fly for, to zKillboard for their records and to EVE's image server for pictures, as for [intel](#intel-channels). Never the pictures of the client, and never your own characters. Without an alert that's on and has it ticked, no name is read or sent. Those listed in [Intel](#intel) by then are still asked about by their IDs, while you look at them.
- **What it needs**: EVE's UI Scaling at 100%, and a region that holds the names, not only the flags: in Local its compact list, on the overview the Name and Type columns. The Corporation and Alliance columns, with their tickers, help to be sure. EVE's font is taken from your EVE install. When names can't be read, the alert says so and the Intel tab why, as far as it can tell, and the alerts go on as they were.
- **How sure it is**: a name is shown only if every letter is clear and EVE has a pilot of that very name, who flies for the corporation and the alliance shown next to it. One that the column cuts off is completed from those seen in Local, if it can only be one of them. Those it isn't sure about are counted as more pilots.

**Pause Threat Watch** (Shortcuts tab) pauses and resumes both watchers with one key, with a desktop notification each time; the Intel and Alerts tabs show a Resume button while paused. The pause isn't saved: Dopamisk starts watching. What was on the overview or in Local before the pause doesn't alert again when it resumes; what arrived during it does.

Wayland only for now, on compositors with `ext-image-copy-capture` (Hyprland; the region box needs Hyprland). Elsewhere, make the alert, take a snapshot with `dopamisk local-scan-snapshot` and write where the list is in it. In `config.toml`:

```toml
[local_scan]
region = { x = 230, y = 610, width = 24, height = 420, client = [2560, 1440] }

# A character whose layout differs gets its own region.
[local_scan.regions]
"Other Character" = { x = 40, y = 380, width = 24, height = 600, client = [2560, 1440] }
```

#### Intel channels

The **Intel** tab of the settings lists the chat channels where your corporation, alliance or coalition reports hostiles. Dopamisk follows them in EVE's chat logs, so a character must have the channel open and EVE's "Log chat to file" must be on. Pick a channel from those found in the logs or type its name, and set the region it covers when it's only one: that settles which system a shortened name means. **Intel Counts For** sets how long a report is taken as current, at most a day (`expire_secs` under `[intel]` in `config.toml`): after that it's under **Earlier** in [Intel](#intel), and off the map.

With **Kills from zKillboard** ticked, as it is to begin with, the kills zKillboard gets are intel as well: the attackers are where the kill was, until they're seen somewhere else.

To tell pilots' names from other words, Dopamisk asks ESI, EVE's public API, about the words in these channels that could be one, and gets from zKillboard who was active lately. The answers are kept in `~/.cache/dopamisk/pilots.json`. Nothing is asked of either while no intel channel is set.

A link in these channels to a scan on [dscan.info](https://dscan.info) or [adashboard.info](https://adashboard.info) is read from that website, once: its ships are in [Messages](#intel), and count like those of any other report. The website only sees that somebody asks for the scan. No other link in a message is ever opened by itself.

**Intel Watchers**, on the same tab, are websites that tell who's in Local in the systems they watch, if your corporation or alliance has one that offers it: ask whoever runs it for the address and how to log in, with a key of your own or with your login's cookie, copied from your browser. The [map](#map) has a tower by each of those systems, and the Intel window lists those with somebody in Local, and an **Intel Watchers See** [alert](#alerts) tells you what they see. The key or cookie is kept in your system's keyring, and a watcher is only asked while an EVE client runs. When the website sends the cookie anew, Dopamisk keeps the new one instead, as a browser does, and so stays logged in while it asks. When the website logs you out, Dopamisk tells you once, with **Log In Again**. See [docs/intel-sources.md](docs/intel-sources.md), also for the formats if you run such a website.

#### Friends and hostiles

Wherever Dopamisk shows pilots and ships, it tells those who are with you from the others. A friend has the flag EVE gives them before their name, which is in blue: a green star for your corporation, a blue star for your alliance, a blue plus for good standing. The others have an orange or red minus for bad standing, or a yellow equals sign for none. Those are EVE's own colours, but for the yellow, which is grey there. If your main's overview has others, the flags take them, but for one that's off, grey or black there. If your accounts' overviews differ, Dopamisk has to know which account your main is on: see **Accounts** in [Settings > EVE > Sync](#settings-sync). Friends and hostiles are counted apart ("3 hostiles", "2 friendly"), and a friend's loss is a "Loss", in red, where a hostile's is a "Kill".

- **Your corporation and alliance** are known without anything to set up. For your **contacts**, with their standings, log in with EVE: see [EVE logins](#eve-logins). The **Intel** tab of the settings says whose were read, and when.
- Somebody Dopamisk knows nothing of has no flag, and counts as hostile. So does a ship nobody said whose it is: it has a `?` while friends are there.
- With several characters, what your main says of somebody counts first, and the others only where it says nothing. Your own characters are always friends.
- A system with only friends has no glow on the map, opens no card by itself, and isn't new in [Intel](#intel). Friends' ships are blue on the map, with a small plus.
- Friends don't set off an **Intel Is Reported** [alert](#alerts), unless you name them in it. An alert never waits to find out: if only friends turn out to be there, its notification says so. A desktop notification, the only kind there is on GNOME and X11, stays as it was sent. **In-Game Threat** goes by what your client shows.

To know, Dopamisk asks ESI for the IDs of your characters by their names, then who they and the pilots reported or scanned fly for, by their IDs, and again now and then; with a login, also for your contacts, every 15 minutes. Your contacts are only kept in memory, and go when you log out, or when the keyring is locked and Dopamisk finds it so. A map opened on its own with `dopamisk map`, without Dopamisk running, can take half an hour to hear that you logged out elsewhere. Nothing is asked before there's an intel channel, an alert that looks at kills, an In-Game Threat with **Look Up Who They Are**, or a list of pilots scanned.

#### Intel

All the intel there is is in two lists: **Systems**, where hostiles are, over the [map](#map) by its Intel List button, and **Messages**, what came in, word for word, in the **Intel** window, below Map in the Main Window. The search and the two lists above them are the same for both: change them in either.

**Systems** has a row per system: how long ago, how many jumps from your nearest character, and a line for each source with what it said. Who and what is there comes first, then the last kills. A system reported clear says so, and of what. A big fight shows a few pilots and ships and counts the rest. What nobody has spoken of for a while (**Intel Counts For**, five minutes to begin with) is under **Earlier**: for an hour, a day for what EVE notified you of, and as long as Dopamisk runs for what an alert asked for.

- Click a row to show its system on the map, with its card: what each source said, the pilots with their tags and how dangerous they are, and **Show Messages** for that system's alone, and **New Alert**, or **Edit Alert** if one asked for it. A wormhole's opens in place.
- A bell marks what one of your [alerts](#alerts) asked for, also when the alert was pausing.
- Rows wait a moment while the pointer moves over them, so they don't move as you click.

**Messages** has the last hour, a line each, with the time in EVE. A message that names no system is always listed, as nobody knows how near it is. Click a pilot's name or portrait to open their page on zKillboard, or a logo or ticker for their corporation's or alliance's.

**Sources** chooses whose intel is shown, each with its icon in front of what it said:

- each of your [intel channels](#intel-channels), and **Other Chats**, where an alert of yours found something;
- **zKillboard**, for kills;
- **Threats**, what your own clients showed when an alert went off: hostiles in Local, what's new on the overview, or something that happened to one of your characters. An **In-Game Threat** alert has [who they are](#who-they-are) if it looks that up;
- **EVE Notifications**, [what EVE tells you](#eves-notifications), for the characters whose login allows it;
- **Intel Watchers**, each by its name, for who they read in [Local](docs/intel-sources.md);
- **Dopamisk**, such as a website with mining sites that stopped answering, or one that logged you out.

**Only This**, on one of them, leaves out the others. A source you untick is gone from the list, also what alerts asked for; the notifications still come.

Kills come from all of New Eden, so to begin with only what's within 9 jumps of any of your characters is listed. The list next to the search changes that to 7, 5 or 3 jumps, your characters' regions, the regions open on the map, all of New Eden, or **Only Alerts**; another number of jumps goes in `config.toml` (`jumps` under `[[intel.windows]]`). What an alert asked for and what EVE notifies you of are listed however far they are. The bottom of the window says how many of all are listed ("5 of 49 Systems"): point at it to see why the others aren't.

Search finds what was meant as well as what was written ("sabre" also finds it in Chinese), and the pilots of a corporation or an alliance by the start of a word of its name, or its ticker ("fed" finds those of Prime Federation).

The menu behind the ⋮ at the Intel window's top right has **Enable Compact Mode**, the order (the newest message first or last), and what's shown: **Pictures**, **Region**, **Source Names** and the **Reporter**. The ⋮ of the list of systems has its order: the newest or the nearest system first. In a narrow window the sources are icons alone: point at one for its name.

- What's new has a dot until you've had the pointer on the list. The number on the window's icon, in the Main Window and in the [dock](#dock), is how much from your alerts is new, of what the window lists. A dot means there's only other news.
- **Open Intel**, at the top of the list over the map or in a notification, opens the window.
- It works with every window closed, and writes no intel to disk. When Dopamisk starts it has the reports from an hour back, and the kills less than a minute old, or as old as the map's cards for new intel get, if they stay longer.

For **Pictures**, on to begin with, Dopamisk asks about the pilots and ships in the rows you scroll to, by their IDs: ESI for who the pilots fly for, and EVE's image server for the pictures. With it off, the list asks for neither. About the pilots of a row you open it also asks zKillboard for their records, as the [map](#map)'s cards do. When you search, ESI is asked for the names and tickers of the corporations and alliances that the pilots listed fly for, by their IDs, a few at a time and once a month at most.

Intel used to be in two windows, Intel Reports and Feed. What you had chosen in them is taken over, but for the options that are gone: hiding pilots, camps or wormholes alone. A kind you had left out of the Feed is now left out altogether, also what alerts asked for of it.

#### Intel Scanner

**Intel Scanner**, below Intel, opens in a window of its own. In the game, click in Local's member list or the directional scanner's results and press Ctrl+A then Ctrl+C: the scan opens by itself, or press **Paste**.

- A list of pilots, or a copy of the Fleet window, becomes a table: corporation, alliance, how dangerous they are, whether they fly in gangs, what they've flown lately, and what zKillboard tags them with (Cyno, Blops, FC, Ganker, Awox...), by its rules and in its colours: point at the tags for what they mean. [Hostiles](#friends-and-hostiles) come first. Click a column to sort by it, click a pilot, corporation or alliance to open its page on zKillboard, or double-click a pilot's row. Totals per alliance, corporation and militia are beside it.
- A d-scan becomes ships by class and by type, structures and the rest, all of it or only what's on or off grid.
- A d-scan copied while a player holds one of your characters has a red line over it, with the [Tackled](#alerts) alert on: who's held, by whom and in what, and the alert's two texts to copy. It's there if the one who's held copied the scan, or another of your characters in the same system. The ship that holds them is marked in the list, or, if there are several of its type, as one like it: a d-scan doesn't say who flies what. Once you share the scan, its link is in the text for Discord. EVE's log doesn't say when a tackle ends, so a minute after the last attempt the line turns quiet and says how long ago that was; it says they got away only if they jumped through a stargate.
- **Copy as Image** puts the scan on the clipboard as a picture, for a chat. It doesn't show who's your friend. But if you leave your friends out of the table, they aren't in the picture either: whoever has the same list can tell who's missing.
- **Share on dscan.info** puts the scan on [dscan.info](https://dscan.info), a website players share scans on, and its link on the clipboard, for an intel channel. It's all that you copied, your own characters and whom else you leave out included, and anyone with the link can see it. Nothing goes there before you click.
- The options (**Show Options**) turn the opening off for either kind, leave out your own characters, your friends if you like, and the pilots, corporations and alliances you name, and pick the columns.
- **Close All Scans**, behind the window's `⋮`, clears the tabs. **Close Other Scans** keeps the one you're looking at.

To notice scans, Dopamisk looks at text as it's copied, on your computer only. **Take Copied Mining Data**, in the Mining tab of Settings, turns off all that's about mining; the Mining window's **Paste** still takes it. A list of pilots is taken only while an EVE client has the focus. Anything that isn't a scan, what's in a [mining hold](#mining), nor about [sites to mine](docs/mining-sources.md), is dropped at once, never kept, logged or sent, and what password managers mark as secret isn't read. The pilots' names go to ESI and their IDs to zKillboard; the answers are kept in `~/.cache/dopamisk/scanner.json`. A d-scan is sent nowhere, unless you share it.

#### Mining

**Mining**, below the Intel Scanner, opens in a window of its own and works on every desktop. It has, from EVE's game logs, what's left of a survey scan and what that's worth, ore by ore and per m³, and who mines, how fast, and how full each hold is. Click a column to sort by it.

- **Sites**, the first tab, lists every ore and ice site Dopamisk knows of, from what you copied and from [websites](docs/mining-sources.md): the system nearest to your characters first, and in it what pays the most a m³. It has the site's ID, what it's worth when it's full, whether it's there or when it's back, and who knows of it. Choose the kind, and how many jumps away. Click a site to see what's in it, or right-click it to show it on the map or copy its ID. What you copied can be removed with the ×, and **Undo** brings it back.
- Each mining session has a tab: its own scan, what's left, what was mined and by whom, and the pace. One begins by itself, with a survey scan or the first ore, and ends after an hour without either, or with a scan of another site; **New Session** ends it at once and opens an empty tab. Those that ended stay as they were, eight tabs at most, also over a restart. Close one with its ×, or all behind the window's `⋮`: it's gone for good. What's in the holds is as it is now, so it's only in the newest tab, and stays known when you close it.
- A tab is called after its site, the way many name their bookmarks: "HED-GP - ABC-123 - Large Veldspar Deposit". Dopamisk knows the site and its ID once you copy the Probe Scanner's results while you're in it, and some by the ores you scan alone; until then the tab says where and when the session began. **Session Names**, in the settings under Mining, changes how the names are made. Double-click a tab to give it a name of its own, and leave that empty to get the site's back. Right-click it for **Copy Name**, for the bookmark in EVE.
- For what's left, copy a survey scan: expand all ores in the results, click one, then press Ctrl+A and Ctrl+C. It's an estimate, as only your own characters' mining is taken off.
- Scan the site again, now or hours later, and its session goes on: the first scan stays the start, and what's gone but isn't in your logs is **Mined by Others**, up to the last scan. Dopamisk knows a site by the rocks nobody touched, or by its ID. If nothing says so but it could be the same, it goes on and asks: **It's Another Site** puts what came since in a tab of its own, and **Undo** puts it back. A site that came back has more ore than was left, so it gets a new tab.
- A site opened in Sites, or with the pickaxe on the [map](#map), has a tab with a map icon until you scan it: what's in it when it's full, ore by ore, and what that's worth. Nothing is counted there, and it isn't kept over a restart. Your first survey scan or ore in that system takes its place. If you have a session there, the pickaxe opens that.
- Dopamisk learns what a full site holds from your own survey scans, on your computer only. For that it has to be sure which site you're in: copy the Probe Scanner's results there within 2 minutes of the survey scan. If you scanned more than Dopamisk knew of, the site is worth "at least 58M", and "up to 58M" once two sites had exactly the same. Scan before you mine, as a scan only has what's left. Or say it yourself: if nobody mined there yet, click **Keep Them** in the line under the tabs, or right-click the session's tab for **Use as Full Site**, and that scan counts at once, instead of all before it. It needs a scan from before your first ore, with all its groups open. If Dopamisk doesn't know the site, choose its name there. **Forget Scanned Amounts**, in the tab of a site opened from the map or Sites, goes back to what's known without your scans. **Undo** takes back either.
- **Prices**, by what's left, says what the session's ISK are counted at. Click it for **Compressed**, the default, as that's how ore is traded, or **Raw**, for a buyer who takes it as it's mined, and for how much the **Buyer Pays**, in percent of the price. Each session keeps its own, also one that ended; what new ones begin with is in the settings, under Mining. These are EVE's average prices over all regions, not Jita's nor what a buyer pays; their tooltip and the settings say when they were updated. A number with a `*` is at the other price, as EVE has none for the one you chose.
- **Holds**: the arrow left of a character shows what's in theirs, raw and compressed. How much a hold takes depends on the ship, so it needs an [EVE login](#eve-logins). What depends on skills is corrected the first time EVE says the hold is full, or set **Hold Size** yourself.
- **Pace** is that of the last 10 minutes. It takes 5 minutes of mining to tell, or 3 if your modules finish at even times: "in 3m" says how long at most, and a "~" that it's of the first rounds only.
- The logs don't tell of ore moved by hand. So how much is in a hold isn't known until the first compression or full hold, only what came in since, "6.6k+": at least that. Or you say: **click in the mining hold in EVE and press Ctrl+A then Ctrl+C**, and it's set for the character whose client has the focus. If that isn't known, the window asks whose it is. **Paste**, **Set from Clipboard** and Ctrl+V do the same for the character you picked. A number with "~" is counted, one without is what you copied.
- After you moved the ore, press **Clear Hold**, or **Clear All Holds** behind the window's `⋮`. **Undo** takes back the last copy or clearing.
- A copy counts as a hold only if all of it is ore, ice or gas and it fits the ship. A hangar with nothing but ore looks the same, so Dopamisk always says whose hold it set.

**Hold Reminder** (Mining tab of Settings, off by default) reminds you to compress, with a soft sound and a small notification with the character's portrait, their ship, how full its hold is and what's in it. It works without the window too. **When a Hold Is Nearly Full** comes once per filling, at 75% unless you choose from 50 to 95%, and stays silent while it isn't known what's in the hold. **Every N Minutes**, from 1 to 60, needs no login: the time runs only while one of your characters mines, and starts over when one of them compresses. Choose whose holds it's for, by account as in Sync, the sound (one of Dopamisk's, one that's installed, or your own file) and its volume, and whether the card is shown: it's with the [notifications](#alerts), stays as long as they do or while you point at it, and has a cross to close it.

#### Map

**Map**, the first of the features in the Main Window, is also in the tray menu and opens with `dopamisk map [NAME]`, which takes a region or a system. Without a running Dopamisk, that command opens the map alone.

- **New Eden** is all of it: drag to move, turn the wheel to zoom, and names and details come out as there's room. Click a region's name to open it in a tab of its own. **Nearby** has the systems around your main, or around any other: as on their region's map, with those of the neighbouring regions moved up to the gates that lead there.
- **Follow** keeps the map on one of your characters: **Main**, **Active Character** (the character of the EVE client you used last, switching as you switch clients), or any of them by name. It goes from region to region with them until you open another region, and when they get near an edge of the map, it glides to bring them back to its middle; for 4 seconds after you move the map, it leaves it where you put it. Nearby, the jump range and `Enter` are about them too. On KDE, GNOME and Sway, Active Character only sees clients that run through XWayland, as they do unless you set `PROTON_ENABLE_WAYLAND`; where Dopamisk can't tell which client has the focus, the choice's tip says so and the map follows your main.
- Click a system for its card: everything reported there, with the icon of who said it, its last hour, who holds it, and buttons to go on from it. It opens beside the system, which is marked by corners with a line to the card, and stays until you close it (×, `Esc`), pick another or click elsewhere; the map moves if there's no room.
- Right-click a system, on the map, in the list of intel or by its card's title, for what can be done with it; the `⋮` on its card and `Shift+F10` open the same menu. **Set Destination** and **Add Waypoint** have the system, then the structures there that one of your characters may see, by kind, and the NPC stations, each with an outline of its type. Small icons after a name say that your characters have assets, a home station or a jump clone there, by what [Assets](#assets) and the map's icons keep; point at it for how many items and clones, and for whether one of them is docked there, if an [alert](#alerts) or [Intel](#intel) has asked EVE where they are. The structures found the last time are there at once. If that was more than an hour ago, or sooner if EVE didn't answer it all or another character logged in, EVE is asked for them again when you open a system's menu or card, and when the character the map follows, or else your main, stays in a system for 20 seconds with the map open; a name that's known is asked for again after a day. What's new waits while you point at the list, so that nothing moves under the pointer. A long list has a field at the top: type to filter it, by name, type ("keepstar") or kind ("citadel"), and `Enter` picks the only one left. **Places in Menus**, in the options, leaves types out, such as Ansiblexes, and the menu then says how many places are missing; where your characters have something is always listed. **Clear Route** takes the route away. **Characters** chooses whose routes these change: everyone who has an EVE client open on this computer, or those you tick. **Show Assets**, **Copy Name**, **New Alert**, and the system's pages on Dotlan and zKillboard are there as well.
- A system with intel glows by how recent it is, with how many hostiles were reported. New intel as near as [Intel](#intel) lists it opens a shorter card by itself for a minute, or as long as you choose in the options (**Card Duration**), counted from the last report, the two nearest to your characters at most; after that it opens when you point at the system. Corners and a line show which system each one is about. Close one with its ×, or all of them with `Esc`: it opens by itself again only for newer intel.
- A system that one of your [intel watchers](docs/intel-sources.md) watches has their tower by its name: its eye open while no hostile is in Local, full and red while some are, and the tower crossed out when nobody knows, as Local wasn't read for a minute: that doesn't mean it's clear. Its cards say when Local was read, and which watcher says so.
- By the systems' names are your characters' portraits, and icons for where they have a home station, a jump clone or assets; point at one for whose it is and in which station. A click on the assets' icon, or on **Assets** on a system's card, shows them in [Assets](#assets). When you zoom out they stay, on small plates with a line to their system, or to several close together. Each is switched on and off in the options, next to **Icons**; assets are off at first. Assets are asked of EVE every hour at most, and clones every ten minutes, only while the map is open and their icons are on. A place that you hid in [Assets](#assets) has no icon.
- The Intel List button, at the top right to begin with, lists the [intel](#intel) by system over the map, with what's new in it on its corner. Drag it anywhere on the map: it stays there, also in its corner when the window changes size, and the list opens on the side with room. `Esc` or the right button puts it back during a drag. Right click it, or press `Shift+F10` on it, to send it to a corner or back where it was. The list has the Intel window's choices. A click on a system shows it on the map, with its card. Cards open by themselves for intel as near as chosen there, whatever its sources.
- The map shows all the intel there is; your [alerts](#alerts) decide what interrupts you. What one of them asks for has a small bell on the system's card and in the list, also when the alert was pausing: point at it to see which. What the list leaves out keeps its colours and its ships on the map, and its card opens when you point at it. **New Alert**, on the card of a system you click, starts an alert for hostiles reported there: widen it, choose its sound, and save it.
- Up close, the ships reported go around their system, eight at most, with the outlines EVE's overview has. A faint ship with wings is a hostile whose ship nobody named. They turn for five minutes after the last report, then stand still; if your desktop asks for reduced motion, they never move.
- **Legend** shows or hides what the colours, the icons and the ships stand for.
- The button at the end of the options switches these off one by one: cards that open by themselves, tags and danger, pictures (portraits, logos, ships and ore), ships around systems. Tags and danger, and pictures, go from the notifications as well.
- **Colours** shows security status, hostiles, the last hour's jumps, ships destroyed or NPC kills, sovereignty, what there is to mine, or how far a ship with a jump drive reaches. Gates have the colours of the two systems they join, as in the game. The jumps, kills and sovereignty come from ESI, asked once an hour while the window is open. Who holds a system has the colour the game gives them, so two neighbours can share one.
- **Mining**, among the colours, shows where ore and ice sites are available, where all is mined out and when it's back, for all of them or only ore, ice or Mercoxit. ESI doesn't know them: they come from what you copy in the Probe Scanner or a sovereignty hub's window, or from your alliance's page with mining timers, set up in the settings under **Mining**. An available site is the icon of its ore, ice or gas, or of the mineral it's for, under the system's name: point at the icon for the site, or click it for the system's card, or at the system for all its sites in words, with those mined out and when they're back. The card of a system you click has a row for each: click it for the m³ of a unit, about how much a m³ is worth, how long it takes to come back, and who said so and when. A site that several of them know, by its own name or by its upgrade's, is one row: small icons show who knows of it, your scan (three circles) or a website (a globe), and the bright one is whose word counts if they disagree. What your own scan of a system didn't have is dimmed, "Not in your scan 5m ago". Dopamisk knows what some sites hold when they're full, the larger ones of the prospecting arrays above all: those say what that's worth, "up to 3.0B", and list their ores. How much is left there only a survey scan tells. The pickaxe opens the site in [Mining](#mining). **Site Labels**, beside the choice of sites, puts each site's name after its icon, where there's room. The worth is from EVE's average prices of the compressed ore, or the raw one if you choose that under **Ore Prices** in the Mining settings, asked of ESI once an hour at most, only while Mining is shown and there are sites. See [docs/mining-sources.md](docs/mining-sources.md).
- The two buttons at the bottom right: **Focus Current Location** shows where your main is, or whoever you follow, without following them from then on, and **Fit to Window** shows everything.
- Keys: arrows move, `+` and `-` zoom, `Space` or `0` shows everything, `Enter` shows where your main is, or whoever you follow, `F` turns following on and off, `Ctrl+F` searches, `Esc` closes the cards that opened by themselves, then the one of the system you picked, then the list of intel (during a drag of the Intel List button, it puts the button back).

While the map is open, Dopamisk asks about the pilots it shows on cards, about those in the list of intel while it's shown, and while a [notification](#alerts) about intel or a kill is on screen about those on it, and no others ([Intel](#intel) asks for less, about its own): zKillboard for their records, ESI for who they fly for, and EVE's image server for pictures. Only their IDs are sent, a few at a time, and for notifications and cards you didn't open yourself no more than 30 records at once, then one every two minutes. The answers are kept in `scanner.json`, `groups.json` and `pictures/` in `~/.cache/dopamisk/`. With tags and danger switched off, zKillboard isn't asked for records; with **Pictures** off, no picture is fetched for any of these, nor for [Assets](#assets); [Intel](#intel) has an option of its own.

#### Assets

**Assets**, below Map, shows what your characters have, and where, for all of those [logged in with EVE](#eve-logins): a line for each station, structure or system, with how many items are there, how far it is, their volume and their value. Click one to see what's in it, and a ship or a container to see what's in that.

- Opened from a system on the [map](#map), it shows what's there alone: the button with the system's name, under the search, brings back the rest.
- **Search** finds items by their name, the name you gave them, their group ("frigate") or category, and by the place, system or region they're in, in all ships and containers. Several words all have to fit: "jita tritanium".
- The lists beside it choose whose assets to show, what to sort the places by, and who jumps are counted from: your nearest character, or one of them.
- **Filters** show only some of it, as in EVE's own window: tick one under the toolbar, or several for only what all of them let through, as in EVE. The funnel hides that line and says how many are on, and the count at the bottom says how much is left out. Four are there to begin with. **New Filter** makes your own: add conditions on an item's name, category, group, quantity, volume, value, character, place or distance, choose whether all of them have to fit or any, and give it a name; the list shows what it finds as you go. Numbers can be short: "1.5b", "20m". Right-click one, or click its `⋮`, to change or remove it. They're kept in `config.toml`, also which ones are on: those you leave on are on the next time.
- Right-click a place, or click its `⋮`, for what can be done with it. **Set Destination** and **Add Waypoint** send it to EVE, and **Clear Route** takes the route away, for the characters ticked under **Characters**, or everyone logged in who has a client open on this computer: the same ones as on the [map](#map). Dopamisk then says who it was sent for, and who not and why; EVE doesn't say whether the route changed. **Pin** keeps a place at the top, **Hide** puts it under **Hidden**, at the end.
- Each item has its picture, and a ship its pilot's portrait when you show several characters. They come from EVE's image server, which is asked for the kinds of items you scroll to, and for your characters' portraits: not how many you have, or where. They're kept in `~/.cache/dopamisk/pictures/`. With **Pictures** off on the [map](#map), none are asked for, and the rows are lower.
- Values are EVE's own average prices over all regions, so an estimate. Blueprint copies have none.
- EVE only names a structure to characters who may dock there: others are an **Unknown Structure**. One with only planets' goods in it is shown as a **Customs Office or Skyhook**, which is a guess.

EVE has a new list once an hour, and it's only asked for with the window open; how old it is is at the bottom right. The last one is kept in `~/.cache/dopamisk/assets/`, which only your user can read, with what you pinned and hid. **Log Out** deletes that character's, and the last one's takes what you pinned and hid with it. Apart from the pictures, nothing about it is sent anywhere but to EVE's API.

#### Alerts

The **Alerts** tab has the rules. Only **Tackled**, below, is there from the start. No other goes off until you make one: without any, the tab says so, and adds the most useful one in a click (hostiles reported within 5 jumps of your characters). Or press **New Alert** and go step by step: what sets it off, the details, then what to do. The sentence above the buttons says what you made. [Go back](#back-and-forward) as you like: nothing you chose is lost. Look at something else before you add it, and the list has a link back to it. The alerts work as long as Dopamisk runs (`dopamisk start`), with every window closed.

- **Intel Is Reported**: any pilot or ship, pilots and ship classes you choose, a gate camp, bubbles, a wormhole, an ESS or a skyhook, from and to a number of jumps from a system, from one of your characters or from any of them. It needs your [intel channels](#intel-channels). **Also Look at Kills on zKillboard**, ticked to begin with, counts the killers and their ships as reported where the kill was. [Friends](#friends-and-hostiles) don't set it off unless you name them, nor do kills they had a part in. **Only Undocked Characters** leaves out the characters that are docked: it needs an [EVE login](#eve-logins) for each of them. Those that aren't logged in, and those EVE doesn't answer for within two seconds, count as undocked, so that no alert is missed.
- **Intel Watchers See**: what your [intel watchers](docs/intel-sources.md) see in Local. Hostiles appear where there were none, another joins them, at least so many are there, the system is clear again (see **Good News** below), or a watcher can't see it any more. From all your watchers or those you tick, near your characters or a system, for any pilot, those you name or ship classes when the website says what they fly. Your friends never count, and its title tells reds from neutrals, "1 red, 2 neutrals in HED-GP", by your standings, or as the website says until EVE does. What a watcher says when Dopamisk starts, logs in or asks again after a while is where things stand, not news. It goes off for each change once, each system and each kind of change resting on its own, and a pilot who left and comes back within 10 minutes doesn't count again. Messages has a line for each of those changes, with the bell when an alert went off for it.
- **In-Game Threat**: **Tackled**, an alert of its own, see below, or any of these together. *From EVE's game logs*, for each of your characters: **Attacked**, **Decloaked**, but not by what you name, such as a stargate, and **In Combat**, which counts whom they shoot, too. **Only by Players** leaves out the rats, and **Only If Their Name Has** all whose name, ship or ticker hasn't what you type. *From your clients' windows*: **A Hostile in Local** and **Something New on the Overview**, see [Local threats](#local-threats) and [Overview threats](#overview-threats). The first time, its details have you show Dopamisk where each is in the EVE window, for all your characters. From then on the **Intel** tab is where to change that, choose the overview's tabs and see what each client shows; the alert only says so if something has to be put right. An alert for these two alone isn't held back for a minute as the others are, as those who come after the first are news too: with a pause you choose, those who come during it are only in [Intel](#intel). With more in one alert, the pause is that of each: a fight doesn't keep a new hostile in Local from being told. Its desktop notification is critical unless you choose otherwise. Local and the overview also work without a panel (`dopamisk daemon`), with desktop notifications only. If you used the watchers of 1.0.0, those that were on are alerts now, and do what they did.
- **While You Play**: combat is over, a character is out of charges, done with an asteroid, or invited to a conversation. EVE writes these, and the attacks above, in its game logs, so "Log game info to file" must be on, and the game in English. An alert from before that has some of both sorts goes on as it was.
- **EVE Notifies You**: what EVE tells one of your characters in its notifications, such as a structure under attack, fuel running low or a war: see [EVE's notifications](#eves-notifications).
- **Somebody Writes**: a message in any chat channel your characters have open, by its channel, its sender or its words.

**Tackled** is in the list and on to begin with: a player scrambles or disrupts one of your characters. Remove it as any other, and **New Alert**, **In-Game Threat** has it again, with your texts. Its notification has a red edge and is above all others, which are cut short while it's there. It names who's held, by whom and in what, where, and for how long, with what you want to be reminded to do: a list for each ship you care about, and one for all others. A sound plays, and the edge of the screen turns red for a moment. No other alert's pause holds it back. **Copy for Fleet** and **Copy for Discord** put a text on the clipboard for you to paste: Dopamisk sends nothing. The button beside them brings the character's client to the front, as a click on its preview does. EVE's log doesn't say when a tackle ends, nor tell of bubbles: a minute after the last attempt the notification turns quiet, and two minutes later it goes. Its cross closes it at once, with the sound and the red edge: it only comes back for a new tackle, by another player or after a minute without one. The two texts can be copied from the [map's](#map) card of the system, too, for an hour; a text copied then says "last held 4m ago". A rat's is a small orange one without a sound, which goes after 10 seconds; **Only by Players** leaves it out. EVE's log calls a rat by its bare name, as it does a pilot if the overview shows no more of them, so a rat only counts as one if that character's overview has shown somebody's ship or ticker, in their logs of the last 30 days or since, which Dopamisk remembers: until then it's as if it was a player. Its pencil opens its page, with all of this to change, the texts and the lists. **New Text** there makes another text for Discord, by a name: **Copy for Discord** still copies the main one in a click, and the arrow at its right has the others. For the ship you fly yourself, log in with EVE again if Dopamisk asks for it there; without it all works the same, but leaves your ship out. On GNOME and X11 it's a desktop notification, with the sound, and the texts are copied from that card. An alert of your own for the same attempt ("Attacked", "In Combat", or "Warp Scrambled", which was something to tick before) still does all it did, for rats too, but shows no second notification while Tackled has one. Only one sound plays: that of an alert with "Warp Scrambled", or Tackled's if there's none or it can't be played.

An alert shows a notification, sends a desktop notification, plays a sound, or does several of these. Its desktop notification has a **Desktop Urgency**: low, normal or critical, which most desktops keep on screen until dismissed and let through Do Not Disturb. Most aren't repeated for a minute, or for as long as you choose. **Try It**, in its form and as ▷ in the list, does what it would do. Alerts given the same **Group** are switched on and off together. In [Intel](#intel), what set off an alert has a bell.

The notifications show over the game and never take the keyboard, and you choose their monitor and place. **Try It** shows one there, or says why it couldn't. **EVE's Monitor**, unless you choose another, is the one with the EVE client you used last, looked up each time a notification shows. On Sway it's the monitor you used last that shows a client, and without a client, or if your desktop doesn't say, it's the first one from the left. They work on KDE Plasma, Sway and Hyprland; on GNOME and X11, desktop notifications are sent instead. One about intel or a kill shows what the map's card for new intel does, with the map closed too: how far it is first, how many there are, a camp or bubbles, then two pilots and two ships, those the alert names first, then the most dangerous and the biggest, and how many more. Others are words. Click one for its details: every pilot and ship, with links to zKillboard, all that was said, by whom, where and when, and which alert it's from, with buttons to show the system on the map, open the kill on zKillboard, or edit the alert. It then stays until you dismiss it with its cross. A desktop notification is the one your desktop shows, where and for how long it's set to.

**Good News** says when what an alert told you of is over: a system is clear again, by an intel watcher or in an intel channel, or a tackled character jumped away. It comes once, and only if an alert told you of it before and hostiles were still told of there in the last half hour. The notification of the hostiles there turns into a green one, or into nothing if you untick **Show a Notification**, and a soft sound of its own plays instead of the alert's: choose another one, or none. An alert without a notification or a sound has none for its good news either, and so has one for intel watchers without **Clear Again**. The sound stays silent for a few seconds after an alert's, to never cover it.

Each alert has its own sound: one of Dopamisk's nine, one installed on your system, or your own file. Those installed are listed by theme, from `sounds/` in `~/.local/share`, `/usr/local/share` and `/usr/share` (or your `XDG_DATA_HOME` and `XDG_DATA_DIRS`): put a file in `~/.local/share/sounds` to have it in the list. Picking one plays it. **Choose Another File** takes one from anywhere. They are played with `pw-play` (PipeWire) or `paplay` (PulseAudio), for 15 seconds at most. If a sound's file is gone later, the screen says so under its alert.

The rules are in `config.toml`:

```toml
[alerts]
volume = 70

[alerts.popup]
screen = "DP-1"            # Optional: EVE's monitor without it
spot = "top-right"
side = 24                  # Pixels from the left or right edge
edge = 80                  # Pixels from the top or bottom edge
secs = 10                  # How long a notification stays

[alerts.good_news]         # Optional: what's here is what it does without it
show = true
sound = "two notes"        # false for none

[[alerts.rules]]
popup = true
sound = "warning"          # Or the whole path of a file, installed or your own
repeat_secs = 60           # 0 to alert each time
urgency = "critical"       # Optional: of its desktop notification, "normal" without it
when = { what = "intel", of = ["pilots", "gate-camp"], near = { system = "Jita" }, to = 3 }

[[alerts.rules]]
popup = true
repeat_secs = 0
urgency = "critical"
when = { what = "threat", of = ["local", "overview"] }

[[alerts.rules]]
popup = true
sound = "warning"
repeat_secs = 3600         # For the same structure and the same kind of news
when = { what = "eve", of = ["attacked", "running-low"] }
```

#### EVE's notifications

An **EVE Notifies You** [alert](#alerts) goes off for what EVE tells your characters in its notifications, also while none of them is in the game. Choose from eight kinds: **Structures Attacked** (also shield or armor gone, and destroyed), **Structures Running Low** (fuel, Magmatic Gas, power), **Other Structure News**, **Sovereignty**, **Moon Mining**, **Wars**, **Corporation** (who applies, joins or leaves) and **Anything Else**. Each character needs an [EVE login](#eve-logins); one from before Dopamisk had this has to log in once more.

- **It's late**: EVE gives its notifications to programs up to ten minutes after they happened. So each says first how long ago it was, and the details when. For seconds, nothing replaces the game.
- What several of your characters are told is one notification, and its details say who was told.
- Unless you choose otherwise, the desktop notification of an alert for attacked structures or sovereignty is critical.
- During a long attack, the same kind of news about the same structure comes once an hour, unless you choose otherwise. "Shield gone" after "Attacked" still comes at once. If much comes together, two are shown, what's in danger first, and a third counts the rest, which [Intel](#intel) has.
- When Dopamisk starts, only what happened in the last 15 minutes sets off an alert. What you were told just before you restarted it may come once more.
- **To see that it works** on a day without news, the alert's details list the latest that EVE gave Dopamisk, however old, and ▷ shows one again as the alert would.
- EVE decides who is told what: about a corporation's structures, only those with the right roles there.
- A new kind that Dopamisk doesn't know yet is in the group that its name suggests, or else under **Anything Else**, and named as EVE's developers call it.
- EVE is only asked while such an alert is on, its form is open or [Intel](#intel) lists them. They stay in memory: Dopamisk writes nothing of them to disk, and **Log Out** forgets them. A desktop notification is your desktop's from then on.
- To name who and what they're about, the IDs of pilots, corporations, stations and planets in them go to ESI, without saying who asks.

## Configuration

Config file: `~/.config/dopamisk/config.toml`

Auto-generated on first run. Key settings:

```toml
display_width = 1920
display_height = 1080
panel_height = 0           # Set this if you have a taskbar/panel
eve_width = 1037           # ~54% of display width
eve_height = 1080
show_previews = true       # Spawn previews (false = daemon-only)
preview_width = 320        # Preview width in px
preview_height = 180       # Preview height in px
display_mode = "Previews"  # "Previews" or "List"
positions_locked = false   # Disable drag on previews + list
mark_fleet_commanders = true  # Chevrons on whoever commands a fleet, wing or squad
enable_mouse_buttons = true
forward_button = 276       # Button 9
backward_button = 275      # Button 8
minimize_inactive = false  # Minimize clients when cycling away (saves resources)
close_to_tray = false      # Closing the last window keeps Dopamisk running in the tray
start_in_tray = false      # With close_to_tray: launch to the tray, no window
check_for_new_versions = true  # Ask GitHub for a newer version at the start
reopen_windows = true      # Open the windows again that were open when Dopamisk stopped
```

Per-character jump shortcuts live under `[character_hotkeys."Name"]` with `vk` and optional `modifier`; the settings write them for you.

## Architecture

- **Daemon mode**: Maintains window manager connection and state in memory for instant cycling
- **Unix socket IPC**: ~2ms command latency (vs ~50-100ms process spawning)
- **Non-blocking activation**: Fire-and-forget window switching
- **Native mouse support**: Direct evdev access for universal mouse button detection

## Requirements

### Display Server Support

Dopamisk supports **Wayland** (compositor-dependent) and, on a best-effort basis, **X11**:

- **X11** - All features, best effort
- **Wayland - KDE Plasma** - Full support via wmctrl (XWayland)
- **Wayland - Sway** - Full support via swaymsg
- **Wayland - Hyprland** - Full support via hyprctl
- **Wayland - GNOME** - Cycling + previews work (via XWayland/EWMH); auto-stack is disabled because Mutter blocks applications from positioning windows. GNOME-on-Xorg supports everything.

### Dependencies

**Required:**
- **wmctrl** - Window management on X11 and KDE Plasma Wayland

**Wayland-specific (compositor tools):**
- **KDE Plasma:** wmctrl (uses XWayland compatibility)
- **Sway:** swaymsg (included with sway)
- **Hyprland:** hyprctl (included with hyprland)

**Install:**
```bash
# Arch
sudo pacman -S wmctrl

# Ubuntu/Debian
sudo apt install wmctrl

# Fedora
sudo dnf install wmctrl
```

**Optional**, for alerts: **notify-send** (libnotify) for desktop notifications, and **pw-play** (PipeWire) or **paplay** (PulseAudio) for sounds.

For **mouse button support**, add yourself to the `input` group (see Mouse Bindings section).

Dopamisk needs **libxkbcommon** (with its X11 part) to start, whichever command you run. X11 and Wayland desktops already have it. Dopamisk's windows draw with Vulkan, or OpenGL where Vulkan is missing.

## Wayland Support & Known Limitations

**What works:**
- Mouse buttons (native evdev support, no external tools needed)
- Window detection and cycling (all supported compositors)
- Window stacking (KDE/Sway/Hyprland; not GNOME Wayland)
- Previews (XComposite + XRender via XWayland)
- Auto-detection of display server and compositor

**Limitations:**
- GNOME (Wayland): auto-stacking is unavailable. Mutter does not let applications position windows, and there is no extension-free way around it. Client cycling and previews work normally via XWayland, and the Restack button is hidden on this session. GNOME-on-Xorg supports everything (including stacking), but note the GNOME Xorg session is being removed upstream (GNOME 49+/Fedora 43).

## Building from Source

```bash
# Install Rust (Dopamisk needs the latest stable)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Build
cargo build --release

# Binary at: target/release/dopamisk
```

The build needs the development files of libgbm (Mesa), libxcb, libxkbcommon (with its X11 part), fontconfig and freetype, and pkg-config:

```bash
# Arch
sudo pacman -S --needed mesa libxcb libxkbcommon libxkbcommon-x11 fontconfig freetype2 pkgconf

# Ubuntu/Debian
sudo apt install libgbm-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libfreetype6-dev pkg-config
```

## Credits

Dopamisk is inspired by [Nicotine](https://github.com/isomerc/nicotine), the EVE multiboxing tool by [Isomerc](https://github.com/isomerc). It started as a fork of Nicotine, and its multiboxing features build on Isomerc's work. Thank you!

The pages for EVE's own settings are inspired by [EVE Wrench](https://github.com/eve-wrench/eve-wrench-app), whose lists of confirmations and drones Dopamisk uses. Thank you!

What mining sites hold when they're full is mostly from the [EVE University Wiki](https://wiki.eveuniversity.org), under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/): see [docs/eve-data.md](docs/eve-data.md). Thank you!

## License

MIT, but for `assets/eve/contents.json` from the wiki (CC BY-SA 4.0): see [LICENSE](LICENSE.md), which keeps Isomerc's copyright for the code from Nicotine, Nohus's for the parts inspired by [Rift](https://riftforeve.online) (MIT), and Tim Kunze's for those from EVE Wrench (MIT).
