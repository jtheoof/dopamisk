# Dopamisk design guidelines

Status: draft, 2026-12-17. This is how Dopamisk's windows should look
and behave. It applies to the settings, the map and any later
window. It's written for whoever changes the UI, people and agents
alike, and it's the reference the `ui-reviewer` agent checks against.

## Goal

Dopamisk should look at home next to the EVE client: it should read
like one more Photon window, not like a generic desktop app. It should
not be a copy of CCP's UI:

- No CCP logos, icons, art or screenshots in the repository or the
  binary. EVE Sans Neue is loaded at run time from the EVE shared
  cache, never bundled (the region map's font loader does this).
  Outlines drawn by us after the overview's are fine where players know
  them by heart, such as those of ships on the map, of structures in
  menus and of the Opportunities window.
- Same visual language (dark, quiet, dense, colour only where it means
  something), with our own layouts and our own words.

CCP doesn't publish Photon's design system. These values were measured
from screenshots of the live client and cross-checked with Rift
(MIT, Nohus), which reproduces the same look.

## Principles

1. **Dense and small.** The reference is the client at UI scale 100% on
   a 3840×2160 screen without desktop scaling, and that's the size we
   want. Don't scale controls or text up to the usual desktop sizes.
   All sizes below are logical pixels at scale 1.0. Follow the
   desktop's scale factor if the user sets one, but never add our own.
2. **Quiet chrome, colour for meaning.** Surfaces are near-neutral greys.
   The accent marks state: selected, hovered, checked, primary action,
   focus, and who's the main. Green, red and the warning colour carry meaning, never
   decoration.
3. **Outlined, not filled.** Buttons and fields are thin outlines over
   a faint tint. A filled accent block is rare and reserved for the
   primary action of a dialog.
4. **One line of help, not a paragraph.** A section gets a short dim
   subtitle. Longer explanations go behind a `?` icon or on the site, not in a
   tooltip.
5. **Theme-driven.** Every colour derives from four theme colours, as
   in EVE's colour themes, so a theme change recolours everything.
   The exceptions are pilots' tags, in zKillboard's colours, their
   flags, in those of the main's overview, and the colours to pick from on
   the Overview page, which are EVE's own.
6. **Snappy.** The window answers in the next frame, as the game does:
   no fades, no delays, no waiting. See Responsiveness.

## Reference screenshots

These are kept outside git (they are CCP's art), on the maintainer's
machine in `~/Pictures/Screenshots/`, all named
`swappy-screenshot-20261217-*.png`.
They were taken at UI scale 100% on 3840×2160, with the custom theme
"Nord" and compact mode off unless noted.

| File suffix | Shows |
|---|---|
| `145722` | Settings → Display & Graphics: sidebar nav, sections, form rows, dropdowns, disabled dropdowns, buttons, checkboxes, footer bar |
| `145804` | The same, with a dropdown open |
| `145822` | Wallet: window header with tabs, tab bar, filter dropdowns, table, green/red amounts |
| `145830` | Wallet settings tab: checkboxes, number input with spinner |
| `145909`, `145917` | Overview: tinted rows, sorted column header; `145917` has a hovered row |
| `150004` | Confirmation dialog: secondary (Yes) and primary (No) buttons |
| `150126` | A disabled dropdown, close up |
| `150224`, `150234` | Search field empty with placeholder, then focused with text and a clear button |
| `150256`, `150302`, `150308` | Context menus: icons, separators, submenus, warning item |
| `150325` | Tooltip |
| `150356`, `150401` | Map: systems, gates, security status, labels, map controls |
| `150424` | Colour theme picker: presets and the custom Nord theme |
| `150513`, `150522` | Locations window, normal and compact mode: tree, footer buttons |
| `150549`–`150609` | Dopamisk today: Display, Characters, Hotkeys, Sync, Threats tabs |
| `151645` | Settings → Audio: sliders, disabled sliders, nested checkboxes |
| `151732` | Window context menu with radio choices |
| `152726`–`152841` | Settings → User Interface in each preset: Photon, Carbon, Amarr, Caldari, Gallente, Minmatar, ORE, Servant Sisters (window transparency at Full, blur on) |

And of 2026-12-19, named `swappy-screenshot-20261219-*.png`, with Photon:

| File suffix | Shows |
|---|---|
| `102920`, `102940` | Personal Assets: the places closed, and with one open |
| `103014` | Its Search tab |
| `103036`, `103051` | Context menus of a place and of an item |
| `103116`, `103127` | Inventory with "My filters", then with one ticked: the filtered count |
| `103540` | "Item filter", where one of them is edited |

And of 2026-12-21, named `swappy-screenshot-20261221-*.png`, with Photon:
the menu behind a window's `⋮`.

| File suffix | Shows |
|---|---|
| `105812` | A chat channel's: its title, settings under two grey headings, submenus, checkboxes |
| `105826` | Locations': only how the window looks |
| `105838` | Fleet's: groups of actions and checkboxes, the dangerous one last |
| `105848` | Overview's: two actions with icons |
| `105902` | Drones': a checkbox, and radio buttons under "View Mode" |
| `115635`, `115641` | Compare Tool: the filter by the list, which says "Filter Active", then `⋮` with radio buttons that have no heading |
| `115659`, `115707` | The market: the filters behind a button next to the search, then `⋮` with extras of the window |

Not covered yet: a focused button, progress bars, notifications (ours
are described under Components).
EVE has no toggle switches: use checkboxes.

## Theme

EVE themes have four colours. We use the same model, under our own
names:

| Seed | EVE key | Use |
|---|---|---|
| `primary` | `accent` | selection, checks, sliders, primary action, focus outline |
| `secondary` | `focus` | second accent (card headers, links); not a text colour |
| `background` | `tint` | window background tint |
| `warning` | 4th key (an interned marshal string, not decoded yet) | warning, alert, destructive; not a text colour |

`secondary` and `warning` are never text colours: on some themes they
miss 4.5 against the surfaces (Minmatar's `secondary`, Nord's dark red
`warning`). Labels over groups of rows use `text-secondary` instead.

The presets, measured from the theme picker (`150424`), in the picker's
order (`primary`, `secondary`, `background`, `warning`):

| Preset | Colours |
|---|---|
| Amarr | `#a38264` `#ffee93` `#07030d` `#f39058` |
| Caldari | `#9ad2e3` `#48c7bf` `#030e0e` `#dc8c2e` |
| Carbon | `#e5e5e5` `#e0e0e0` `#000000` `#f39058` |
| Gallente | `#58bf9a` `#6db09e` `#0a090f` `#f39058` |
| Minmatar | `#d05c3b` `#9d452d` `#030909` `#f39058` |
| ORE | `#ddb825` `#55999c` `#030805` `#de8b78` |
| Photon (EVE's default) | `#58a7bf` `#58a7bf` `#060a0c` `#f39058` |
| Servant Sisters of EVE | `#e55252` `#a1dde0` `#070d11` `#c0b337` |
| Nord (the maintainer's custom theme) | `#88c0d0` `#88c0d0` `#1f2126` `#803018` |

The Nord values match the settings file exactly, so the picker
measurements can be trusted.

### Dopamisk's own theme

One theme for all of Dopamisk's windows, chosen in Settings > Display >
Theme (`[window_theme]` in config.toml, left out until something is
chosen):

- **Use In-Game Theme of** a character, the main at first: see below. The
  dropdown with the character is on the radio button's line, so that they
  read as a sentence, and a screen reader has them as one name.
- **One of EVE's presets**, those above.
- **A custom theme**: four colours with EVE's own names for them (Primary,
  Accent, Background Tint, Alert), typed as "#RRGGBB", or as the one line
  that EVE's Edit Theme copies and pastes. A new one begins as what's
  shown. The windows are the preview: each colour shows in all of them once
  it's whole. Cancel goes back to what there was before; a theme that was
  removed has an Undo.

What's picked is shown as it is, unless something couldn't be read with it:
text is a light grey in every theme. Then the background is darkened, and
the others lightened, until every text has its 4.5; what's lit is toned down
the same way. Edit Theme says which colour is shown as what. The presets and
Nord stay as they are (`Seeds::readable` in `tokens.rs`).

On Hyprland, the previews and the client list have the windows' colours too,
wherever those come from, and change with them, unless `theme` in config.toml
has some for them (elsewhere they're X11's, whose colours are fixed). At
launch they wait for EVE's settings to be read, rather than show in other
colours first (`dopamisk daemon`, which has no window, reads them once).
`[preview_colors]` goes over any theme; with an `active` that the theme's text
isn't read on, the name takes a lighter or darker one of the theme, unless
`active_text` is set. The flags of friends and hostiles are from the main's
overview, whatever theme is shown.

### A character's in-game theme

Dopamisk reads the theme from the EVE settings files, which it already
parses (`src/eve_settings/marshal.rs`), and recolours itself when they
change.
Found on 2026-12-17 by switching a character from Nord to Photon and diffing
against a backup:

- **Which theme:** `core_char_<character id>.dat`, group `windows`, key
  `wndColorThemeID`. A preset is a path, and not always its display
  name: Photon is `UI/ColorThemes/Photon` but Servant Sisters of EVE is
  `UI/ColorThemes/SOE`. The other six IDs aren't confirmed yet: the log has
  each ID that's met ("EVE theme ID"). A custom
  theme is a UUID, e.g.
  `a5bc3bf9-15ce-49e6-bc02-2eab1ff44e4a` for Nord.
- **Custom theme colours:** `core_user_<account id>.dat`, key
  `custom_color_themes` = `{version: 1, themes: [{id: <uuid>, name,
  tint, accent, focus, <4th>}, ...]}`: a list of entries, each with
  its `id`, not a dict keyed by UUID. The 4th colour sits under an
  interned key. Colours are `#AARRGGBB` strings (`#ff88c0d0`).
  Dopamisk's reader also accepts a dict keyed by UUID.
- **Flags:** `core_user_<account id>.dat`, group `overview`, keys
  `stateColors` and `flagStates2`: see Friends and Hostiles.
- **Presets:** their colours aren't in the settings files, so Dopamisk
  ships the table above.
- **Fallback:** Photon, when there's no main, the file can't be read,
  or the ID is unknown. The Theme section says when a character's settings
  aren't found.
- **Not followed:** "Match theme to active ship" (`shiptheme`).
  Dopamisk has no ship.

### Active window tint

EVE's "Only tint active window's background" (`only_tint_active_window`
in `core_char_<id>.dat`, a boolean) controls where the `background`
seed shows:

- **Off:** every window's background is tinted with the theme.
- **On:** only the focused window is tinted; the others fall back to a
  neutral dark grey. The tint then doubles as a "this window has focus"
  cue.

With a character's in-game theme, Dopamisk takes that character's value; with
a theme of its own, it's a checkbox under it. Each Dopamisk window
(panel, map) picks `surface` from the tinted or the neutral set
depending on that setting and on whether it has focus. The previews
and the client list are excluded: they mirror EVE clients.

### Deriving the surfaces

Measured across the eight presets (`152726`–`152841`) and Nord:

- **Checks, radio dots and slider handles are `primary` exactly**, in
  every theme.
- **Window backgrounds are dark in every theme**, close to the `tint`.
  EVE windows are translucent (transparency at Full, blur on), so the
  game scene behind them shifts the measured values by a few steps.
  Dopamisk windows are opaque, so we fix a formula that lands where
  EVE does:
  - `surface` = `background` + white 3% (Nord `#1f2126` → `#26282d`,
    measured `#232425`; Photon `#060a0c` → `#0d1113`).
  - `surface-raised` (the dock) = `background` + white 5%.
  - `surface-header` (header and footer bars) = `surface` + black 10%.
- **Unfocused windows** with "Only tint active window's background" on:
  the background drops to a neutral near-black, `#0d0d0d` (the
  unfocused Wallet in `145822`). Focused windows are clearly lighter
  and tinted.
- **Selection strength varies by theme** in EVE: the selected sidebar
  item is `primary` at 14% (Carbon) to 33% (Gallente) over the
  sidebar, darker accents getting more. We use fixed strengths
  (hover 16%, list selection 12%, nav selection 25%) and rely on the
  contrast test to catch a theme where text on them gets too faint.

## Colour tokens

Measured on the Nord theme. "Mix" means the seed blended over the
surface at that opacity, which is how the client derives them. Every
token lives in one theme module. No colour literal anywhere else, but
for zKillboard's colours in `src/pilots/tags.rs` (see Pilots' Tags), EVE's
flags in `src/eve_settings/overview.rs` (see Friends and Hostiles) and
the map's in `src/map/colors.rs`.

### Surfaces

| Token | Value | Derivation | Seen in |
|---|---|---|---|
| `surface` | `#232425` | window body | settings panel |
| `surface-raised` | `#28292a` | white 2% over surface | settings sidebar |
| `surface-header` | `#212326` | background seed, slightly darker | window header, footer bar |
| `surface-sunken` | `#202022` | black 10% over surface | dropdown and input fill |
| `surface-popup` | `#242526` | surface, opaque | open dropdown list |
| `surface-menu` | `#272327` | surface + white 2% | context menu |
| `surface-tooltip` | `#060303` | near black, about 90% opaque | tooltip |
| `map-background` | `#000000` | pure black | map |

EVE windows are translucent over the game. Dopamisk windows are
desktop windows: keep them opaque.

### Lines

| Token | Value | Derivation |
|---|---|---|
| `border-field` | `#363738` | white 8% over surface: dropdowns, inputs |
| `border-popup` | `#393a3b` | white 9%: open dropdown list |
| `divider` | `#252526` to `#3d393c` | white 2–10%: header rule, menu separators |
| `border-control` | `#446068` | primary 38%: secondary buttons |
| `border-primary` | `#88c0d0` | primary 100%: primary button, focus |
| `checkbox-border` | `#303030` | neutral grey |

### Text

| Token | Value | Contrast on `surface` | Use |
|---|---|---|---|
| `text-strong` | `#e9eaea` | 12.9 | section headers, window title, selected tab and nav |
| `text` | `#c6c6c6` | 9.1 | labels, values, list rows, menu items |
| `text-secondary` | `#919292` | 5.0 | subtitles, help, column headers, placeholder (`#8d8a8a`), unselected tabs, group headers |
| `text-disabled` | `#636364` | 2.6 | disabled values (exempt from contrast rules) |
| `text-disabled-label` | `#757676` | 3.3 | label of a disabled row (exempt) |

EVE also has a `text-muted` (`#858585`, unselected tabs): it's 4.3 on
Nord's surface, so Dopamisk merges it into `text-secondary`.

No text shadow. EVE draws one (Rift too) because its windows are
translucent over the game; Dopamisk windows are opaque, and EVE makes
the shadow optional anyway.

### State

| Token | Value | Derivation |
|---|---|---|
| `hover` | `#2a363b` | primary 16% over the row: nav items, secondary buttons, checkbox and radio rows (box and label), dropdown and input frames |
| `pressed` | `#3e4e56` | primary 25%: a control held down (button, dropdown, key binding, checkbox and radio rows, title bar buttons), primary button included. Ours, computed: no screenshot shows one |
| `selected` | `#333f43` | primary 25% (EVE: 14–33% by theme; 17% in Nord): selected nav item |
| `selected-item` | `#313c41` | primary 12%: highlighted dropdown item |
| `section-bar` | `#2f373a` | primary 12% over `surface`: the bar of a section's title. Only `text-strong` is read on it |
| `control-fill` | `#2a3033` | primary 8%: secondary button |
| `control-fill-neutral` | `#2a2728` | white 5%: dialog secondary button |
| `primary-fill` | `#3f4e53` | primary 33%: primary button |
| `primary-hover` | `#46585e` | primary 40%: primary button under the pointer, an icon of the dock while it's dragged |
| `selected-bar` | `#88c0d0` | primary 100%, 1 px, left edge of the selected nav item |
| `tab-underline` | `#b0b0b0` | light grey, 1 px under the selected tab (not the accent) |

### Meaning

| Token | Value | Use |
|---|---|---|
| `positive` | `#8dc169` | gains, "clear", success |
| `negative` | `#ff5056` | hostiles, losses, errors, blocking conditions (measured `#ff454b`, 4.4 on Nord's surface: a step lighter) |
| `friend` | `#6ea8ff` | who's with the player, and how many: ours, as EVE's blues are too dark to read. Near `primary` in some themes, so a name in it always has its flag |
| `mine`, `others` | `#b48cf0`, `#a3a8aa` | what the player's characters and others mined of a site, beside what's left of it in `primary`; always with a word. The violet is the same in every theme, or `#5fd39a` where `primary` is much like it |
| `warning` | theme `warning` seed | caution, destructive menu items (the orange `!` on Close) |
| `act-on`, `act-on-ink` | `#f39058`, `#0b0e14` | what to act on, such as a full hold, the way to hostiles in Nearby's rows, and words on a ground of it; the same in every theme, as a theme's `warning` can be too dark to read. With a sign or words, never the colour alone |
| `alarm` | `#ff5056` | one of the player's characters is held; the same in every theme |
| standing colours | from the overview rows: blue `#141b2b`, green `#0b130c` row tints | threat lists |

### Security status (map, system names)

From Rift's `SecurityColors.kt`, which matches the client:

| ≥ 1.0 | 0.9 | 0.8 | 0.7 | 0.6 | 0.5 | 0.4 | 0.3 | 0.2 | 0.1 | ≤ 0.0 |
|---|---|---|---|---|---|---|---|---|---|---|
| `#2c75e1` | `#399aeb` | `#4ecef8` | `#60dba3` | `#71e754` | `#f5ff83` | `#dc6c06` | `#ce440f` | `#bb1116` | `#731f1f` | `#8d3163` |

### Map colours

What systems are coloured by, measured in the client's map in December
2026. Colours of data: the same in every theme, in `src/map/colors.rs`.

It's chosen in **Map Filter**, as the client calls it: a dropdown in groups
(Travel, Combat, Territory, Resources), with the client's names where it has
the same, and always with a search field (see Search in a dropdown): with the
groups it's long already, and more are to come. Only what works is listed.

What's counted (jumps, ships and pods destroyed, NPC kills) goes from yellow to
orange, one ramp for all:

| Jumps in the client | 1 | 5 | 11 | 22 | 32 | 39 | 62 | 64 |
|---|---|---|---|---|---|---|---|---|
| Colour | `#edbe33` | `#edbb32` | `#f1b731` | `#efab2c` | `#ec9c26` | `#e89324` | `#ef831f` | `#f1831f` |

We have five steps of it, so that the legend can say what each is. The
last is ours, for what's busier than anything in the pictures:

| Step | 1 | 2 | 3 | 4 | 5 |
|---|---|---|---|---|---|
| Colour | `#edbe31` | `#efaf2d` | `#ec9c26` | `#ef831f` | `#e8691a` |
| Jumps | 1 | 10 | 25 | 50 | 250 |
| Ships destroyed, pods destroyed | 1 | 3 | 5 | 10 | 25 |
| NPC kills | 1 | 50 | 200 | 500 | 1000 |

A system without any is grey: `#8a8a87` in the client, quieter in ours.

**What's in the circle.** The client has the number, or the holder's logo, in
a disc of about 36 px from afar, and twice that at its closest zoom. Ours grow
with the zoom too, and from afar the map reads as colours alone:

| Space between two systems | Radius of a system with something in it, or with intel |
|---|---|
| up to 60 px | as any other: a tenth of it, 1.5 to 6 px |
| 60 to 90 px | 6 to 18 px, evenly |
| 90 to 144 px | 18 px: until that's a quarter of the way, in width |
| 144 to 400 px, the closest | 18 to 38 px, evenly |

- **From 75 px apart**, 24 px across, the circle has it. That's where the
  words under the names come out, so the number takes their place.
- **A number** is at 12 px, and from 32, 44, 56 and 68 px across at 14, 20, 24
  and 30 px, the type scale's. It's in black or white, whichever has the better
  contrast: 4.5 to 1 at least, which a test checks.
  Over 999 it's the longest of "1284", "1.3k" and "1k" that fits, and "13k"
  from 10,000 on. Jumps, kills, hostiles and the sites of Mining have one. The
  sites are those the circle's colour tells of: three available, or two mined
  out. The hostiles are those reported, though a gate camp or a spike has the
  colour of more: a spike that nobody counted has the colour and no number.
- **A logo**, for Sovereignty, is round and leaves a 2 px ring in the holder's
  colour, on `map-background`. Until it's there the circle is a full disc. It's
  made in three sizes, 32, 48 and 72 px, so that it's sharp and never shrunk
  by much; while one is on its way, another is there instead.
  With Pictures off, or for a holder without a logo, it stays one, and the
  name is under the system's as before.
- **The holder's name as well, from 200 px apart**: in `text-secondary` under the
  system's name and its intel, of 24 characters at most, then `…`. That's how
  many end before the next system's rings at 200 px. It comes last: where
  something is in the way it stays out, and no name moves for it.
- **Jumps, ships, pods and NPC kills have their 0**, in the grey of a system
  without any, as large as the others, its number as dim as can still be read.
  Before EVE answered there's none: what isn't known isn't 0.
- **A system without anything stays small**, 12 px at most, which makes the
  others stand out. Not one with intel: it grows as they do, empty, so that
  hostiles aren't lost among the numbers. In Security Status and Jump Range,
  which have nothing in the circle, those are the only big ones.
- **Pointed at**, from afar too, a system says in `text` what it is: "75 ships
  destroyed here in the last hour", "Sovereignty: Sample Coalition". Jumps are
  "through this system", as the card says how many jumps away it is too. On
  the card, what's counted is in one line, 24 px high: an icon, a short name
  and the number on the colour it has on the map. The narrow card has no room
  for the icons. What the map shows now has a frame in `text-strong`.
- Intel's ring, the characters' and the one of what's pointed at go around the
  circle, whatever its size, and gates end before it. Names start past the
  outermost, and past the one the system gets when it's pointed at.
- **Words left of their system** end by it, each line of them.
- **Who and what was reported** has 40 characters a line: "Loki, Sabre, Drake,
  Tengu, Ishtar +5". Wider ones had room only far from their system. Pointed
  at, it has all the ships, over more lines; of the pilots, three are named.

**Gates** have the colour of their systems. If those differ, they blend
from one to the other along the gate, evenly in sRGB. A system without a
value is grey at its end too.

| Gate | Share of the colour, in the client | Ours |
|---|---|---|
| In a constellation (`#777776` between greys) | 86% | 86% |
| Out of it, dashed | about 55% | 60% |
| Out of the region, dashed | about 37% | 45% |

Ours are thinner, so the dim ones are a little stronger. On New Eden,
gates between regions are solid at 35%: they cross everything. A gate
shorter than 20 px has the one colour halfway.

**Ansiblexes** are lines in `#00ff00` (`map-bridge`), the client's own, measured
on its map in December 2026: solid and opaque in every theme, as EVE's flag
colours are. They're over the gates and under the systems and the names, 2 px
wide at every zoom. A line is straight, or bent as little as
it takes to keep off the systems between its ends. One with only one end on the
chart is a piece of 70 px with the other system's name, as a gate out of the
region has. The system pointed at says "Ansiblex to HED-GP" in the same green,
and so do both of a system's cards, on a line after the count.
"Ansiblex Routes", under Show in the map's options, switches them off.
It's on at first, and disabled without a login that finds structures. Its tooltip
says when they were read, if EVE answered everything, and the `?` after it who
may use them, and that EVE tells neither that nor which are online. Jumps are
counted by gates alone.

**Sovereignty**: the client has a list of eleven colours and gives each
alliance and faction the one at its ID modulo 11 (`HOLDERS`). Seven
factions have a colour of their own instead (`FACTIONS`). ESI has none of
this. Neighbours can share a colour, as in the client: the names tell them
apart, and the legend has those of one colour together, under one swatch.

| ID % 11 | Colour | | Faction | ID | Colour |
|---|---|---|---|---|---|
| 0 | `#006d32` | | Caldari State | 500001 | `#00b5cb` |
| 1 | `#159b4c` | | Minmatar Republic | 500002 | `#eb3843` |
| 2 | `#6dc367` | | Amarr Empire | 500003 | `#debf12` |
| 3 | `#e83163` | | Gallente Federation | 500004 | `#43b566` |
| 4 | `#b1d672` | | CONCORD Assembly | 500006 | `#c8c5a7` |
| 5 | `#da685e` | | Guristas Pirates | 500010 | `#d74400` |
| 6 | `#cddb8c` | | Angel Cartel | 500011 | `#e1cfab` |
| 7 | `#e4723f` | | | | |
| 8 | `#e2ad61` | | | | |
| 9 | `#e6d48f` | | | | |
| 10 | `#e2e2b7` | | | | |

It was found from a picture of the client's whole map, coloured by
sovereignty (December 2026): our 2D positions were fitted to it, and each
system's colour read and set beside who holds it. 64 of the 68 alliances
follow the rule; the other four hold 1 to 4 systems, too small there to
read. Places 0, 2 and 7 were measured on the discs close up. The others
are the lines of the whole map, which are darker, brought to the discs'
brightness by those three, so they may be a little off.

To check it after a patch: in the client's map, colour the stars by
sovereignty, zoom in on a few holders, and pick the disc behind the logo,
near the middle of the window, where nothing is dimmed. If one is wrong,
look at others with the same remainder: when they're wrong too, that
place in the list has changed; when colours no longer go with the
remainder, the list's length has.

**Sovereignty's timers**, which the flag button puts in place of the holders, have four
blues of their own, ours and the same in every theme. Brighter is sooner:

| | Colour | Circle |
|---|---|---|
| The fight runs | `#62b5f0` | a ring, as much of it as the defender's score, which is in it |
| It starts within an hour | `#a5d8ff` | full, with the time left |
| Within a day | `#4c93c8` | full, with the time left |
| Later | `#2f5a7a` | full, with the time left |

The constellation of a running fight has a band behind its systems and gates, 16% of the
first blue in the background, as its command nodes can be anywhere in there. It's there
with the holders too, but not in Nearby's rows, nor from so far that it would only be a blot.
The legend names it.

**Mining**: the client's map of ore anomalies, which has two blues and the
grey of a system without any (measured in December 2026). Ours mean what
Dopamisk knows:

| | Colour | Dot |
|---|---|---|
| A site is available, or should be back by now | `#98c9d3` | full |
| All are mined out | `#45676f` | full |
| An upgrade makes sites there ("Upgrade installed"), or a source doesn't say whether they're mined out ("Could be there"), and none is available | `#98c9d3` | hollow, 1.5 px, 1 px if it's small |
| Nothing known | grey | full |

The two blues are far apart in brightness, so they read without telling hues
apart. So nothing may dim a dot: names keep off them, and where they can't,
the dot is over the name's plate. From so far that a ring has no room, under
2 px in radius, a hollow dot is grey: dimmer, it would say "mined out". Up close
the number of sites is in it, in the ring's colour if it's hollow.

By the name is what one would go there for. A site that's available, if its
name says what's mined there, is **an icon**, with the site's name after it if
Site Labels is on (below), and no other words: EVE's own of that ore, ice or
gas, or of the mineral an array is named after, as big as a portrait (18 px)
and without the empty edges it comes with, as a rock would be a speck. One a
site, of what its name says first, four at most and then "+2" in
`text-secondary`, which also counts those whose words aren't there. They have
a line of their own under the name and what else is said there, or over it,
and are placed when all names are: a line that has no room isn't there, whole,
and never costs a name its place. They come out with the names, and not from
afar. An icon has a tooltip with the site's name and how it is, and a click on
it opens the system's card, so it has the `hover` and `pressed` fills. The
image server gave the same picture for the grades compared, and a badge of
ours can't be read at that size: the name says it.

The rest has words, up close, ours and never a website's. So has everything
with Pictures off, or until the pictures come:

| | Says | Colour |
|---|---|---|
| Some are available | only those, by an icon or their name alone; "…, back by now" if nobody saw it | `text` |
| Some may be there, and none is available | only those: "…, upgrade installed" or "…, could be there" | `text-secondary` |
| All are mined out | nothing: the dim dot says it | |

Not in the dots' blues: one is nearly Nord's `primary`, which is the
characters' line. Three sites, then "+2 more", which counts only what would be
said; a fourth has the line that "+1 more" would take. Names are whole, but
for those over 50 characters, longer than any of the game's: they end in "…",
before the state. Where there's no room the sites go all together, as a few of
them would look like all.

"Site Labels", a checkbox on the Map Filter line, right of the choice of sites
and there only with Mining, is for those who don't know the icons yet, and on
at first. Each icon then has a line of its own, with the site's name after it
in `text`, as on the card. Three lines, then "+2"; a fourth has the line that
"+1" would take. Labels are placed when all icons are, and only where there's
room for all of a system's. They go under the name, whole, or else with those
over 24 characters cut: "Isogen Prospecting Ar… 3", as a number at the end
stays. Then over the name, but not if there are words under it, or half of a
system's sites would be at each side. Where none of that has room there are
the icons alone, which may be over a name with words under it: that's better
than none. With Pictures off there are no icons, and the checkbox is disabled.

Pointing at a system, from afar too, says all its sites with whole names, each
after its icon, grey if it's mined out, 12 and then "+5 more", in the same two
colours. Only there and on the card is one that's mined out told of, with when
it's back: "…, back in 2h 38m", with "at most" if only the longest it takes is
known, or "…, mined out" if not even that. Where intel has a card, that takes
the place of all this, of the icons and of the name. The list is over the other
names, which stay where they are, starts where the short one is or would be,
stays in the window and drops nothing. A system that's picked keeps the short
one, if it has one: its card has the rest.

On the card a site is a 24 px row: a caret, its icon at 20 px (grey and dimmed
if it's mined out, its place empty if the name doesn't say what's there), its
name, how it is at the right, and who knows of it. A press, Enter or Space
opens it, one at a time, to 20 px lines in line with its name: for each ore
the m³ of a unit and about how many ISK a m³ is worth, how long it takes to
come back, the upgrade it's "From", and a line for each source: what it says
and how long ago, or the ID in the Probe Scanner. Of a site whose contents are
known (`docs/eve-data.md`) it says instead what a full one holds: "13M m³, 232
ISK per m³", its ores without their grades, dearest first, each with its m³ and
what one is worth in `text-secondary`, "17M m³ · 158", and its ISK. While it's
available its row then says "up to 3.02B" and not "Available": never more than
that, as nobody knows how much is left. It's "about 56M" where the amounts are
from before EVE changed its ore sites, and a line under "Full Site" says so in
`text-secondary`, "From before Catalyst (June 2024)", or "From your scans, 26 December
2026". The tooltip of "about" says what that means and how to correct it. "At least
58M" is the most the player's own survey scans had, where nobody knows whether that was
all. Without
contents, a site named after its one ore says "about 240 ISK per m³". The open row has the pickaxe at its right, 24 px, "Open in Mining", if
there's something to open. The card gets longer at its bottom, so its rows
stay where they are. Without room there the sites scroll, and it only grows at
its top if what's open wouldn't fit. A card with sites is never the narrow
one: their names are long.

A site is one row, whoever tells of it and by whichever name: the game's, as
in the Probe Scanner, also where a website or a hub has its upgrade's. The
newest word counts, from when a source first said it, as a website is asked
again and again. A Probe Scanner copy with more than ore sites in it is the
whole list: what others said was there before, and it doesn't have, is "Not in
your scan 5m ago", last, its name in `text-secondary`, and neither available
nor on the map, until somebody tells of it anew, it had the time to come back,
or the scan is a day old. A copy of ore sites only may be some rows, or a
filtered list, and says nothing of the others.

**Who knows of it** is an icon each, 14 px, at the end of the row, in a place
of its own that's the same on all rows: three overlapping circles, probes in
formation, for your scan, and a globe for websites and tables copied from one.
Both in `text-secondary`, they agree, and nothing else says so. If they don't,
the one whose word counts is in `text-strong` and the other in
`text-disabled`. A hub has none: it doesn't know whether the site is there
now, and where it's all there is the row says "Upgrade installed". Their
tooltip, the name's as well, has a line for each source: "In your scan 5m ago,
ID ABC-123". Where all of a card's sites have the same one there are none.
They aren't on the map.

The price is EVE's average one, "about" as it's no offer. The compressed
ore's by the m³ of the raw one, as raw ore is hardly traded, or the raw one's if
the player chose that for new mining sessions; where EVE has none, the other
one's, and the `?` beside it says so. "Unknown" without either. A site named
after a mineral has the ore its array brings, never the mineral: nobody mines
one, and at 0.01 m³ a unit it would read far too high next to the ores.

In the legend the rings are "Upgrade installed" if that's so of all those
shown, or else "Could be there".

## Typography

- **Font:** EVE Sans Neue, regular, loaded from the EVE shared cache at
  run time. Fallback when the client isn't installed: a plain sans
  (decided by the font loader). Not a monospace font. Use tabular
  figures where numbers line up in columns.
- **Scale**, in logical px at scale 1.0, set so EVE Sans Neue's
  capitals stand as tall in Dopamisk as in the client (cap heights
  measured in `145722`, and in the panel with these sizes):

| Role | Size | Cap height | Colour | Seen in |
|---|---|---|---|---|
| detail | 14 | 10 | `text` | form labels ("Display Mode"), dense rows, menu items |
| body | 15 | 11 | `text` | values, list rows, tabs, tooltips |
| subtitle | 15 | 11 | `text-secondary` | one-line section help |
| header | 20 | 14 | `text-strong` | section headers ("Graphic Content Settings"), sidebar nav |
| title | 24 | 17 | `text-strong` | window title ("Settings") |
| figure | 30 | 21 | `text-strong` | the one number a window is about (Mining: what's left, in ISK) |
| count | 12 | about 8 | `text`, `primary` for characters | how many of something, on the map's plates; where a project is and who else contributed, on its card |
| card title | 17.5 | 12 | `text-strong`, bold | a project's name on its card, a corporation's over its projects: Opportunities only |
| part | 18 | 13 | `text` | the title over a part of a page, and how many there are: Opportunities, and a contract's page |

  An earlier reading of the sizes (12 / 13 / 13 / 18 / 22) left every
  capital 1 to 2 px short of the client's.
- **Weight:** headers are regular weight, not bold. Bold is for names
  inside a sentence ("commanded by **Ana Prime**"). Opportunities has bold
  titles, as the game's window does, and so does a contract's page.
- **Case:** Title Case, as in EVE, for window titles, tabs, section
  headers, form labels, buttons and menu items ("Reset Graphics
  Settings", "Copy Settings", "Stop EVE Clients"). Sentence case for
  subtitles, help, tooltips and messages ("These settings allow you to
  tweak performance and quality of the rendering").
- **No "I", "me" or "my":** the panel speaks for nobody. Words that say
  it without anybody come first ("Only Alerts", "Leave Out Own
  Characters", "Take Copied Mining Data", "Choose Another File"), and
  "your" only where one couldn't tell whose otherwise ("Any Character of
  Yours", "Your contacts aren't read yet."). That goes for tooltips and
  what a screen reader says as well. A test checks it
  (`src/panel/wording.rs`).
- **Ellipsis:** none on a button, link or menu item, also when it leads
  to a form or a dialog ("New Alert"). "…" is for what's under way
  ("Press a key…") and for text that's cut off.

## Spacing and density

4 px grid, with Rift's steps: 2, 4, 8, 12, 16, 24.

| Element | Size |
|---|---|
| Control height (dropdown, input, button) | 32 |
| Footer action button | 40 |
| Form row pitch (label + control) | 40 |
| Checkbox and slider row pitch | 28 |
| Nested checkbox indent | 8 |
| Checkbox | 16 × 16 |
| List row (overview, wallet) | 22–24 |
| Dropdown list item | 32 |
| Context menu item | 22, its label 34 in, 7 above the first and under the last |
| Checkbox or radio button in a menu | 24, the box in the icons' column |
| Heading in a menu | 22, as its items |
| Context menu separator | 13 with the room around it, 7 in from both sides |
| Band of a place (assets) | 24, against the next one |
| Item under it, with a picture | 42, the picture 32 |
| Gap between sections | 24, each with its title in a bar (48–64 in EVE, without one) |
| Bar of a section's title | 32 |
| Main Window's entry | 40 high, 44 apart (44 and 48 in EVE's sidebar), inset 12, 24 px icon |
| Form label column | 160 (300 in EVE), control fills the rest |
| Column of a settings tab | 440 at least, two beside each other where they fit |
| Stacked form row | label above, controls the whole width, when they can't fit beside it |
| Window header | 44 |
| List of accounts or characters | 260 wide; characters on cards 8 apart, rows 52 high, the portrait 44, after 16 for the grip and 8 between (or the checkbox, then 8), the line of the account's name 22; accounts in rows of 42, the portrait 32 |

Nothing may overflow the settings at their narrowest, 720 px, nor a
column of 440 px: controls take the
width they're given (flex), with a minimum before they wrap, never a
fixed width in a screen.

## Components

**Window.** Header strip: icon, title (or the tabs themselves as title),
then `⋮`, `—`, `×` on the right. A 1 px divider below. No banner,
no big app name. An action bar at the bottom for window-level buttons,
right aligned. A screen with a toolbar or a form of its own keeps them in
place while the rest of it scrolls, set off by a 1 px divider: the form's
buttons are right aligned too, above the window's. The footer belongs to
the window, not to a screen: "Get Version" there isn't the screen's
primary button, which it may have besides.

Dopamisk draws its own decorations on every desktop, as the client
does, and asks for no server-side ones (so KWin draws no second title
bar, and GNOME gets one at all): the header is the title bar, dragging
it moves the window, right-clicking it opens the desktop's window
menu, `—` minimizes and `×` closes (to the tray when "keep running in
the tray" is on; refused while a write is under way). A 1 px
`border-field` hairline goes round the window where it isn't tiled,
and its edges resize it. `⋮` is left out where there's nothing to put
behind it (see Window menu).

Features open in windows of their own, from the Main Window or the dock:
the same header, with the feature's icon, and no action bar.

A window with several pages has them as tabs in its header, as Settings does.
Pages that belong together share a tab, and have a second line of tabs right
under the header, as in Settings' EVE: never a third. Tabs that only filter a
list, as in Confirmations, don't count: they're over the list, not under the
header. A column at the left is for what the page is about, such as the accounts
or characters, never for going from page to page.

**Main Window.** What `dopamisk start` opens when there's no dock: a
small window with the app's name and a list, the features first (Map,
Intel, Intel Scanner, Notifications, Mining, Opportunities, Contracts,
Assets, until the player changes it), a divider, "Settings" and "About", a divider, "Quit". An entry is an icon (24 px) and
a label at header size, 40 px high and 44 apart, inset 12 px, as in the
sidebar of the client's settings (`145722`, where they're 44 and 48).
Hover: `hover`. One whose window is open has the 1 px `selected-bar` on its
left; none is selected, as the list isn't a place. Pressing an entry, or
Enter or Space on it, opens its window or brings it to the front, without
waiting for the release. Quit acts on release.

With the dock on there's no need for it: Dopamisk opens the settings
instead, and "Open Main Window" is in their `⋮`. Without the dock or a
tray icon, Dopamisk quits once its last window is closed. The first time
it runs, both open, with the settings on Characters. Otherwise it opens
what was open when it stopped, without taking the focus where the
compositor lets it, unless "Reopen Windows" is off.

**About.** A small window: the app's icon and name, its version and
whether it's up to date, whose work it builds on, the licence, a button to
GitHub, and under a divider the notice that EVE's developer licence asks for.
It opens at its own size each time.

**Settings.** Seven tabs: Characters, Display, Shortcuts, Intel, Alerts,
Mining, EVE. The first time it opens on Characters. EVE has what the game keeps in its own files, a page for each kind.
A tab that's wide enough, 960 px as it opens the first time, has its
sections in two columns, and one under the other else: first those of the
left column. What belongs together stays in one column, and what's about
the whole tab, such as an alert that can't be read, is above both. A link to a part of a
tab scrolls to it and marks it with a 1 px `selected-bar` on its left.
Display begins with what's about the clients, the previews' settings in a
narrower column of up to 340 px beside their layout; Dock, System Tray,
Startup and Theme are under both, in two equal ones.
Your Alerts has a group header for each type of alert there is one of, with the
icon and in the order that New Alert has them; Tackled is the first under
In-Game Threat. At the right of each header, over the rows' last button, a small
bell turns all alerts of that type off, or on again. Off, it's crossed out, the
header ends with ", off", the rows are in `text-secondary` and their buttons are
disabled, with "Turn on In-Game Threat first." as the tooltip. Each keeps its own
tick, which can be changed meanwhile. An alert's page still opens from elsewhere, as
from a notification, and says first, in `negative`, "In-Game Threat is off: this
alert does nothing for now." The shortcut "Threat Alerts On or Off" does the
same as In-Game Threat's bell, and says so in a desktop notification. The
player's own groups are under the last header, "Groups", a checkbox each, and
an alert in one ends with "Group: Home", or "Group: Home, off".
Alerts' forms are one column. So is the form of an intel
watcher, which has the whole Intel tab while it's open; the line that
leads back to it is over both columns and doesn't scroll.

**Dock.** The Main Window's list as EVE's Neocom: a 48 px bar in `surface-raised`
along an edge of a monitor, clear of the desktop's own bars, with a 1 px
`border-field` on its inner side. Items are 44 px high with 4 px between
them, a 24 px icon each, the features first, in the Main Window's order
(Map, Intel, Intel Scanner, Notifications, Mining, Opportunities, Contracts,
Assets, until the player changes it), then a `divider` and "Settings". An open window has a 1 px `selected-bar` at
the screen's edge; the one with the focus has the `selected` fill as
well, and its icon in `text-strong`. Hover: `hover`. The name is in a
tooltip beside the bar. Every icon is a window's: no icon opens anything
beside the bar. Intel's has a number or a dot for what's new (see
Intel). Pressing an item opens its window, brings it to the front, or
closes it if it has the focus. Tiled windows make room for the dock,
unless that's turned off; it lies over the others, the full screen game
included. It never takes the keyboard: the Main Window has
every entry, for use from the keyboard. Never having the focus, it stays
neutral when only the active window is tinted.

With "Only on EVE Workspaces", off at first, it's only seen while the workspace
shown on its monitor has an EVE client; Dopamisk's own windows don't count. It
comes and goes with the workspace, in a few frames, and stays from one with EVE
to another. A minimized client counts for the workspace it was on. When a client
closes, its workspace still counts for 30 seconds, so that starting it again
doesn't make the dock blink. Where minimized clients were isn't known any more
once Dopamisk is restarted: if that's all there are, the dock is there. With no
client on any workspace of its monitor, or none running, it's hidden if there's
a tray icon, else it's there, as the way back to Dopamisk. It doesn't go to the
monitor EVE is on by itself. A hidden dock still counts as one: closing the last
window doesn't quit. Its menu closes as it goes, and an icon that's being
dragged goes back.
Only Hyprland and Sway say where the clients are: elsewhere the checkbox is
disabled and looks off, with "Needs Hyprland or Sway." under it, and the dock is
always there, as it is when the desktop doesn't answer.

The features' icons are dragged along the bar to put them in another
order, as the Neocom's; the Main Window follows, as there's one order
everywhere. "Settings" stays last, as EVE's own menu stays first. A drag
starts 4 px from where the button went down: the icon follows the
pointer on `primary-hover`, never off the bar, and the others make room
at once, leaving its place empty. Letting go puts it there. The right
button puts it back: the dock has no keyboard, so there's no Escape. It
also goes back while the pointer is more than the bar's width beside it,
and stays there if it's let go of. So a feature's icon acts on release,
and is on `pressed` until then, or `primary-hover` if its window has the
focus, as `selected` looks much like `pressed`; Settings', and all of
them while the dock is locked, act on press. In the Main Window Alt+Up and
Alt+Down move the feature that has the keyboard, locked or not: the lock
is for a hand that slips.

A right click anywhere on the bar opens its context menu: "Lock Dock",
then "Dock on the Left" and "Dock on the Right", then "Reset Order",
disabled when there's nothing to reset, then "Stop EVE Clients",
disabled while none runs, and "Quit", as in the tray's menu. It's beside
the bar, level with the pointer. A press anywhere else closes it, and so
does the pointer leaving the monitor; it has no keys, as the dock has no
keyboard. The icons' names don't show while it's open, as they'd be in
the same place. Choosing the other side closes it, as the dock moves.
There's no `⋮` in the bar: the `?` of Display's Dock section tells of
the menu.

**List of accounts or characters.** At the left of a page that's about one of
them: a portrait and a name each, the one picked filled as a selected row. The
main's name is in `primary`, but in `text` on a lit row and `text-strong` on
the picked one, with a filled crown after it, 14 px in `primary`, whose
tooltip is "Main"; a long name is cut off before it. Where the others are
ticked to be copied to, as in Sync, the crown is in place of the main's
checkbox and its tooltip has the account and profile too. In Sync, those whose
settings weren't found are last, on no card: an empty checkbox, the name and
"No settings found" in `text-disabled-label`. Characters are on a card
for each account, `surface-raised` with a 3 px edge at its left, `primary` on
the card of the one picked and `border-control` on the others, and the
account's name at its bottom right, at detail size. "No account" is last, with
a grey edge. While somebody there can be moved, a line over its name says
"Drag a character to its account." Dim text on a card is mixed 15 % to `text`,
as in a menu, and is `text` while a character is dragged, as the main's name
is. Accounts and characters are in the order they were created in EVE, an
account by its oldest character, and by name until that's known. An account in
a list of accounts has its characters' names under its own. The order doesn't
change under the pointer.

**One order for the player's characters.** Every list of them, and every row of
their portraits, is in the order of the Characters page, the main in its place
among them. Other players come after them, by name. A menu or a list that's
open changes its order once it's closed. Only three things have another: what
follows the cycle order (cycling and the previews), what's sorted by a column,
a value, a distance or a time, and a notification's "Told To", in the order it
came to them. The Mining window's Miner column sorts by this order as well,
not by name.

Each character that can be moved has a grip at the left of its row, always
there, in `text-secondary` (`text` on the picked row, `text-strong` under the
pointer), with the tooltip "Drag to another account, right click for more".
The pointer is an open hand on it, a closed one during a drag, and the usual
one on the rest of the row, where a click picks. The whole row can be dragged.
One whose name isn't known has no grip, but its place. "Move to Account" in
its menu (right click, the Menu key or Shift+F10) does the same. While one is
dragged, the card it would go to is on `hover` with an edge in
`border-primary`, and accounts without characters come up at the end, where
nothing moves for them. It's saved at once, in Dopamisk's own accounts: EVE's
files don't have it, so it works while EVE runs.

**Tabs.** Text only. Selected: `text-strong` with a 1 px
`tab-underline`. Others: `text-secondary`. No boxes around tabs. The
settings' are in the window's header, after its title, and
fit at its narrowest. More than fit scroll sideways. One that
can be closed has a `×` at its right end, and Delete closes it. One that
can't be gone to yet is in `text-disabled`, with no hover (see Step by
step). Tabs with long names, the Mining window's, share the room before
they scroll: the part that matters least, the site's name, is cut with
"…", and the tooltip has it whole. One up to 140 px wide isn't cut. The
player can name them: a double-click or F2 puts a field in the tab's
place, where Enter or leaving it keeps what's typed and Escape doesn't.

**Section.** Header at header size in a bar of 32 px across the section,
filled with `section-bar`, a faint tint of the accent. Then an optional
one-line subtitle in `text-secondary`, then rows, 8 px in from the bar's
ends, as its title is. No rule under the header. A button for the whole
section is at the right end of the bar, once, rather than on each row.
Rows follow each other at their own pitch (40 for a form row, 28 for
a checkbox or radio row), with no gap; lines of text, group headers
and boxes bring a little space of their own.

**Form row.** Label left in the label column at detail size, control
right, filling the width. Controls in a section line up on one edge.
Stacked, when the controls can't fit beside the label: the label
above, the controls under it across the whole width, as the client's
"Window margin size" (`152726`).

**Group header.** A label over a group of rows, as the client's grey
"PRESETS": detail size, `text-secondary`, a little space above. The
words as they are (names keep their case). It can have an icon before it, 14
px and 8 apart, in its colour.

**Dropdown.** `surface-sunken` fill, 1 px `border-field`, value at body
size in `text`, a small `▾` at the right. The bottom-right corner is cut
at 45°, about 6 px. The `▾` is a small filled triangle, not an
outline chevron. Open: a `surface-popup` list with 1 px
`border-popup`, the current item on `selected-item`. Hover: `hover`
fill. The list opens at once, with no fade or slide, on the current item.
A long one is in groups, each under its name in `text-secondary` at detail
size, and scrolls. Focus: the
border in `border-primary`. Disabled: same frame,
the value (or the placeholder) in `text-disabled`, no focus. The
placeholder turns from `text-secondary` to `text` under the pointer,
to stay readable on `hover` and `pressed`.

**Search in a dropdown.** A list of 10 entries or more has a search field:
about there a dropdown starts to scroll, and it takes reading to find
something. That goes for a dropdown, a submenu and a list of checkboxes
alike, but the lists of checkboxes don't have it yet. What counts is how many
are in it when it opens, so a list of characters or channels has the field
only for a player with many. Map Filter, and All Windows in Window Layout,
always have it, however short the list. Numbers, durations and dates in their
order never have one.

- **The field** is at the top, in the look of a long submenu's (see A long
  submenu): about 23 px high in a dropdown and 28 in a submenu, a magnifier,
  "Search" until something is typed. It has the
  keyboard as soon as the list opens, and stays when the list scrolls.
- **What's found** has each word typed at the start of one of its own, in
  any case: "des" finds "Ships Destroyed", "ice" doesn't find "Services". The
  part that matches is underlined, in `primary` with a little of `text`: on a
  lit row `primary` alone is too faint in some themes. A group without a match
  goes, name and all.
- **The list shrinks** to what's found. The field and the list's top edge stay
  where they are, so only its bottom moves. One that opens upwards, for want
  of room below, keeps its height instead, and so its field stays put too.
- **While something is typed** nothing joins or leaves a dropdown's list: that
  waits until it's closed. A sign alone, such as "-", is as if nothing was
  typed: the list stays whole, with the current choice lit.
- **The keys**: the first match is lit, and Enter picks it, or ticks it in a
  list of checkboxes. Up and Down move. Esc clears the field, then closes the
  list.
- **Other words players use** find an entry too: "rats" finds "NPC Kills".
  One to three an entry, where its own name isn't what they'd type. They
  aren't shown.
- **Nothing found**: "Nothing matches." in `text-secondary`.

**Button.** 32 px high, 1 px `border-control`, `control-fill`, label in
`text`, an optional icon left of the label. The bottom-right corner is cut
like the dropdown. Primary (one per dialog at most): 1 px
`border-primary` and `primary-fill`, `primary-hover` under the pointer.
Held down, either is filled with `pressed` from the moment the mouse
button, or Enter or Space, goes down: it acts on release, but answers
at once. So do dropdowns, key bindings, checkbox and radio rows.
Disabled: border and label at `text-disabled`, no fill. Labels say
what happens ("Log Off Safely"), not "OK". Buttons side by side, 8 px
apart, cut only their outer corners: the first one's bottom-left, the
last one's bottom-right (`145722`, `150004`); a lone button keeps its
bottom-right cut. A button that shows or hides something stays filled
with `selected`, its border `border-primary`, while that's shown.

An icon-only button, for row actions where labels won't fit (Move
Up, Move Down, Remove): a 32 px square with the icon centred, the same
frame, and its action spoken by screen readers in Title Case. Its
tooltip says it as well: an icon alone has to be guessed. A tooltip that
only names the action is in Title Case too.

**A button says what it did.** One that copies or makes something says so in
its own place: nobody looks for a line of small print elsewhere, and its
tooltip would be over one beside it. `Button::act` in the kit does all of
this:

- **What.** While it takes time, what it's doing, "Generating…", in
  `text` after the spinner, or its own icon turning, in `primary`, if
  that's round. Not in the first 150 ms: what's done at once doesn't flicker. Then
  a check and what's there now, "Link Copied", in `text-strong` on
  `primary-hover` with a `border-primary` frame, and a band of light passes over it
  once, in 0.45 s, under the words. They're fainter while it does.
- **Without an icon**, for want of room, the words, the colour and the light say it. A
  link in a sentence that does the same as such a button says "Generating…" in its place,
  and can't be followed.
- **How long.** Done shows for 2 seconds. Then it says what a click does next, which
  can be another thing: "Copy dscan.info Link", once there is one. While it's busy a
  click does nothing, and what can't be done meanwhile is disabled. A call for help
  never is: copied meanwhile, it stays on the clipboard. A button only says "Copied"
  for what's still there.
- **Out of sight**, with another tab open, a line at the top right says it instead.
- **Width.** That of its longest label, all along: nothing beside it moves.
- **Tooltip.** It goes when the button is pressed, and stays away until the pointer has
  left it. While it's busy or done, a button with a label has none.
- **Icons only.** The turning icon, the check and the light say it alone. The
  words are the tooltip then, for a pointer that comes back to it, and a screen reader
  has them in any case.
- **Less motion**, if the desktop asks for it: nothing turns and no light passes. Words,
  icon and colours still change.

What went wrong is a line in `negative`, not on the button, and no tooltip of the
button is over it.

**One action, one name.** An action has the same name, icon and place in
every Dopamisk window. A new control that does what another one does
takes over all three; if it does something else, it has another name. What
it's about goes in its tooltip and in what screen readers say ("Try It:
When a hostile shows up in Local"), not in a name of its own. The same
goes for things: a word for each, in labels and texts alike. These are
taken:

| Name | What it does | Where |
|---|---|---|
| Use the Shared Volume | an alert is as loud as all the others again | an arrow back after its volume, only while that is its own |
| Try It | shows or plays one, as a notification or a sound would come | right of its section's title; in a row, the play icon |
| Preview | says in a box what Apply would change | before Apply |
| Previews ("Show Previews") | the live views of the EVE clients; never "preview windows" | Display, the tray menu and the shortcut |
| Card ("Cards for New Intel", "Card Duration") | what the map shows beside a system about it: a short one, opened by itself for new intel or by pointing at the system, and a fuller one for the system picked; never "popup" | the map |
| New … ("New Alert") | starts making one, in a form | the screen's toolbar, or right of its section's title; also next to the line that says there's none, or the strip it adds to |
| Add … ("Add Alert") | puts what was made, typed or picked in the list | the form's last button, or right of the field |
| Edit | opens the form of one that's there | in a row, the pencil; where the row is only a checkbox, in its menu; for a custom theme the word, right after its name, as there's no end of a row to put a pencil at |
| Show Info | opens the card of a system | in its menu, first |
| Show Assets | opens the Assets window on a system's things alone, which a chip under the search says, with a cross, as for Show Messages, but no step for Back, as Assets has none; whose assets are shown isn't changed for good by it | in its menu, after Show Info; the icon and the line for assets on the map do the same |
| Show on Map | goes to it on the map, with its card | in its menu, first |
| Nearby | opens the map's tab of that name around the system | in the menu of its card, first |
| Open Holder on Dotlan | opens the page of who holds the system | in the menu of its card, after the system's own page there |
| Open on … ("Open on zKillboard") | opens its page on a website, with that site's icon if there's one | in its menu, last; under a message |
| Remove | takes one out of its list | in a row, the cross, last; on a chip, the chip itself; where the row is only a checkbox, in its menu |
| Apply … ("Apply Region", "Apply Graphics") | puts into effect what was set outside a form, and always says what | where the button that started it was |
| Go Back to It | opens a form again that was left with changes | after the line over the list that says so |
| Done | closes a form whose changes show as they're made, and keeps them; Cancel beside it goes back to what there was | under the form, last and primary |
| Save, Cancel | keep or drop the changes of a form | under the form, Save last and primary |
| Switch … Off ("Switch Filters Off") | switches off all that are on, and removes none | under the line that says nothing is left to show |
| Import From | shows what another account has, or what was there before a change, in the place of what's shown, as a change that isn't saved yet | a menu button, right of the line on top that says whose it is |
| Restore for All | gives every account its own back from the backup that's shown | right of the line that says what's imported, over the page's Save |
| Duplicate | makes a copy under a new name, and picks it | beside Rename, over what it copies |
| Pause Blinking, Resume Blinking | stops what blinks on this page, and goes on; no setting changes | right of the preview's title |
| Save When Clients Close | waits for the last EVE client to close, then does what Save does | in Save's place while clients run, on the Overview page |
| Sync Overview, Sync When Clients Close | copies the main's overview to the accounts Sync has, now or after the last EVE client closes | in the place of Discard and Save, when nothing is changed and another account's differs |
| Cancel | also stops something that waits; what's changed stays | alone, in the place of the button that made it wait |
| Undo | takes back the last thing done | after the line that says it was done |
| Undo Anyway | takes back what was set in the game since, too | with Cancel, in Undo's place, once that's said |
| Check | asks an address once, to see what it says | beside the key or the cookie, in the form of a source or a website |
| Pause, Resume | stops asking a source, and goes on | on its row |
| Replace | gives way to paste another key or cookie where one is saved | after "Saved", in the form, before Check |
| Unlock Keyring | has the desktop ask for the keyring's password | on the row of the source whose key is in it |
| Log In Again | opens the form of a website that logged one out, its key or cookie field empty | on its row, where Unlock Keyring is; on its card; after its message in Intel |
| Generate dscan.info Link | puts a scan on that website, for anyone with its link, and copies the link | the Intel Scanner, right of Copy as Image, with an open radar as its icon; in the sentence over a scan copied while tackled |
| Copy dscan.info Link | copies the link again, for a scan that has one | in the place of the button that made it, with the `copy` icon |
| Reload | reads or asks again for what's shown, with the turning arrow | next to what it reloads |
| Close … ("Close V-3YG7") | puts away a window, a tab or a panel; one a Show … button opened is put away by Hide … ("Hide Intel List") | its cross, at its top right (on a tab, at its right end); a box opened by a button: where that button was ("Close the Box"); several at once ("Close Other Scans", "Close All Scans"): the window's `⋮` |
| Dismiss | puts away a message once read | its cross, or after the message |
| Set Destination, Add Waypoint, Clear Route | change the route in the game of the characters ticked in their submenu | the menu of a system (map, its list, its card) and of a place in Assets or Opportunities, in that order; the first with the `map-pin` icon. Set Destination alone is also a button on a project's page: with one place and one character in the game it does it at once, or else it opens this menu |
| Open Contract | opens its page in Contracts | first in the menu that the keyboard opens on a row about one in Notifications, where the mouse has the row itself |
| Copy Text | copies a mail without its links | the menu of an opened mail, first, with the `copy` icon |
| Open in Browser, Copy Address | follow a link in a mail, or copy where it leads | the menu of that link, in that order |
| Copy Intel | copies who the player's clients saw in a system, as a line for an intel channel | a notification of Local or the overview, at the right of the count's line, with the `copy` icon |
| Copy Name | copies a system's name, or a mining session's, for a bookmark in EVE | a system's menu, or the session's tab's, with the `copy` icon |
| Rename | lets the player type another name in the place of the one there is | the menu of a mining session's tab, first, with the `edit` icon |
| It's Another Site, Same Site | answer whether a scan is of the session's site: the first puts what came since in a tab of its own | the line that asks, under the tabs |
| Use Site's Name | gives a renamed session the name Dopamisk makes again | under Rename, only when it was renamed |
| Clear | empties a field, or an optional key binding | its `×`, at its right end, with the tooltip "Clear" |
| Turn Off Alerts, Turn On Alerts | silences alerts without changing them, and lets them through again | a bell, crossed out while they're off: on a type's header in Your Alerts, and beside a system that an intel watcher watches |
| Clear Hold, Clear All Holds | says that a mining hold was emptied, or that all of them were | the icon of a level that goes down: after the hold, in the row's menu, at the end of the miners' header and in the window's `⋮` |
| Intel watcher ("Intel Watchers") | a thing, not an action: a website that says who is in Local where it watches; never "source" or "website" to the player, but in its form for the website at its address. Mining's websites are another thing | Settings' Intel tab, Intel's Sources list, Alerts |

**Key binding.** A button showing the bound key ("F1", "Tab"), or
"None" when there's none. At least as wide as a number field, and
160 px in a form row: it never stretches with the window. Pressing it
arms it: an accent border and "Press a key…" in `text` (Esc is in the
screen's help, and in what a screen reader says), and the next key
pressed is bound, Tab and Enter included. Esc, pressing it again,
clicking elsewhere or moving focus away cancels. The modifier is a
dropdown before it (None, Shift, Ctrl, Alt, Super). With None, the key
does nothing while Ctrl, Alt or Super is held. The mouse's side buttons
do nothing then either, whatever is picked. Where a binding is
optional, a `×` inside it, at its right end, clears it (spoken "Clear
<name>", with the tooltip "Clear"), and looks as a search field's does;
no separate Clear button. Holding it down doesn't press the binding.

**Checkbox.** 16 px square, black fill, 1 px `checkbox-border`, check
mark in `primary`. Label right of it in `text`, on a 28 px row.
Unchecked: the empty black square. Hover: `hover` behind the box and
the label. Disabled: the mark in primary 45% (`primary-disabled`), the
label in `text-disabled-label`, the box unchanged.
A line on what it does, if its label can't say it, is under the label:
`text-secondary`, 24 px in.

**Radio button.** Same as the checkbox, but round: 16 px circle,
black fill, 1 px `checkbox-border`. Selected: a 6 px `primary` dot in
the middle. For two to four choices, a line each if there's something under
them. More than that, use a dropdown.
The themes are the exception: they're chosen by their looks, so each is on a
line of its own with its four colours, in 16 px squares 2 px apart, before
its name, under headings at detail size in `text-secondary`. A line on what a
choice does goes under its label, in the same size and colour.
Hover and disabled as the checkbox's.

**Colour choice.** 16 px squares of the colours to choose from, on 28 px
places, with a 1 px `checkbox-border` edge; the one chosen has a 1 px
`text-strong` frame, 2 px clear of it. Its tooltip is its name. The keyboard
and the pointer are as with radio buttons. Under them a field takes any other
colour, as "#RRGGBB", and **Reset** gives back the one it began with. Disabled:
the squares at 35%.

**Slider.** A 6 px high track across the control column: 1 px
`checkbox-border`, near-black fill (`#0e0e0f`), no filled part. The
handle is a 4 × 8 px `primary` tick. No hover fill: nothing changes
under the pointer, as in the client. No value shown by default; put a
number input next to it when the exact value matters (frames per
second, pixels). Disabled: the handle at primary 45% and the label in
`text-disabled-label`.

**Text input.** Like the dropdown frame, the text at body size, centred
in it. Placeholder in `text-secondary`, sentence case with a capital
first ("Found automatically", "Pick a backup"). A search field has a magnifier on the left and a
clear `×` once it has text, as EVE's: no fill, pressed or not, so the
frame stays whole; the icon in `text-secondary`, `text-strong` under the
pointer and `text` held down, with the tooltip "Clear". The placeholder
turns from `text-secondary` to `text` under the pointer, to stay readable
on `hover`. Number inputs get a small up/down spinner;
holding an arrow keeps stepping, as holding the key does.

**Context menu.** `surface-menu` with a 1 px `border-popup`, items at
detail size 22 px high, an optional icon column on the left, `›` for
submenus, separators as 1 px `divider`. The item under the pointer, or
chosen with the arrow keys, is on `hover`, also a grey one with its reason.
A dangerous item carries a
`warning` icon. It opens at the pointer, with a right click; what has one
also has a `⋮` button that opens it, as nothing else says that it's
there. Systems on the map, rows of the Intel List and characters in
Settings' EVE have none, for want of room: a system has the `⋮` on its card, and a
character is dragged too. With no room below it opens upwards, and to the
left with none on the right. The row it's for stays lit while it's open; a system on the map
keeps its ring, and its short card stays away. Items are in groups: what
shows more of it in Dopamisk (Show Info, Show on Map, Show Assets), what's done in the
game (Set Destination, Add Waypoint, Clear Route), the thing itself
(Expand, Collapse, Copy Name, New Alert), what's
kept (Pin, Hide), and last the websites it opens. An item that can't be
used now is grey, with the reason at its right in a few words ("No client
open").

At its right an item can show whom it's for, as small portraits (on Clear
Route, who has a route), or say its type ("Fortizar"), in `text-secondary`,
mixed 15 % to `text` to read on `surface-menu`. A menu is 400 px wide at most:
what's at the right is cut with "…" first, then the name, and a tooltip has all
of it. Only why an item can't be used is never cut: the name gives way. A
submenu too high for the window scrolls; with no room at either side it goes
under its item, or over it.

**Whose route.** Set Destination, Add Waypoint and Clear Route are for the
characters that are ticked: one choice for all of Dopamisk, kept, and everyone
in the game at first. They're a row of portraits at the top of the submenus of
Set Destination and Add Waypoint, in the order of the Characters page, over the
places and the field, and stay there when those scroll: 26 px round on places of
30, 8 on a line. One that's ticked is in colour, in a 1.5 px `primary` ring. One
that isn't is grey, at 50% and 20 px, without the ring. One that needs a login
is grey too, with an orange "!" at its bottom right, and can't be ticked: the
route goes to the others, and Log In on Characters is under Clear Route. A click
ticks or unticks, and leaves the menu open. Two icons are before them, `primary`
while what they say is so. The first, in the icons' column, is everyone in the
game: it ticks all, or nobody once all are ticked. Whoever comes into the game
is ticked too, until somebody is ticked or unticked by hand. The second ticks
only the character being flown, or else the main, or else the first, of those
who don't need a login; its tooltip says whom ("Only Ana Prime"). That's a
choice like any other: it doesn't follow who is flown afterwards. It's only
`primary` if nobody else is ticked, those who aren't in the game counted. Alt
and a click on a portrait, or Alt+Enter, ticks only that one. A portrait's
tooltip has the name, on a second line the system, after what's wrong if
something is, and last "Alt+Click: only this one", if they can be ticked. Only
who has a client open is there; the others' ticks are kept, and count again once
they're in the game.
With nobody ticked the places are grey, and the first says why at its right
("Nobody ticked"): the submenu still opens. Clear Route has at its right those
of the ticked ones whom Dopamisk sent a route, 16 px each over the end of the
one before: five, then "+7". They're gone once EVE took the clearing, or once
they're in the system the route ends in. It's only as far as Dopamisk can tell,
for EVE doesn't say what's changed in the game: Clear Route is for all who are
ticked, portraits or not. Nothing changes its width for any of it. The arrows
go along the portraits, and up and down between their lines; Space or Enter
ticks. The keys begin at the first place, so that Enter is all it takes, and Up
goes to the portraits. A screen reader hears the name, the system and whether
it's ticked, and of Clear Route "Route sent to Ana Prime". Whoever is in colour
gets the route: who comes into the game while a portrait or a place is lit
joins the row once nothing is, and is left out until then. With one character
in the game there's nothing to choose: no portraits, and a system without
stations or structures has no submenu. The route is theirs, ticked or not; if
they aren't ticked, their portrait is at the right of all three items, and of a
project's button.
Where a system has stations or structures, Set Destination and Add Waypoint
list them:
the system first, then the structures by kind and name, each with its type at
the right, and the NPC stations by planet and moon. Before each name is an
outline of its type, 14 px in the icons' column: one for each size of citadel,
engineering complex and refinery, one for each FLEX structure, a greyed square
for an NPC station, an empty one for what Dopamisk doesn't know. They're
inspired by EVE's overview and drawn by us of lines of 1 px, in the text's
colour, without the overview's tags for standings. One's own places are among
the others, and never left out. Right after their name are the map's icons for
assets, a home station and a jump clone, 14 px and 6 apart, in the text's
colour: a long name is cut before them. The tooltip has the type and the
counts, "Azbel · Home station · 2 clones · 70 items", as screen readers do.
That someone is docked there is only in the tooltip, and what's hidden in
Assets isn't told. One whose type isn't known yet is under Other Structures,
without an outline while EVE is asked; if EVE doesn't tell it, it has the
empty square and "Structure" at its right.

**Signs of types.** In a filter's types (Settings > EVE > Overview) each has
the signs that EVE's own list has for it, at the right end of its row, 16 px
in the text's colour: the ship symbols and structure outlines as elsewhere,
and more in their style. They keep EVE's idea of each, so that players know
them, in our own strokes: never trace or copy EVE's. A group whose types look
different has several, from left to right as in EVE, and one without any in
EVE has none here. An NPC's ship is filled more than a player's.

**A long submenu.** With more than 8 places the groups have a heading in
`text-secondary`, which the keys pass by (Citadels, Engineering Complexes,
Refineries, FLEX Structures, Other Structures, NPC Stations), and a field of
28 px stays above them, "Search" until something is typed. It needs no press:
what's typed while the submenu is open goes there, and finds as in a dropdown
(see Search in a dropdown), also by an item's right side, its tooltip and its
heading. What's found is without the headings. Esc clears the field first,
then closes the submenu: so it has no `×`, which a search field has.
What was found the last time is there when it opens, also after a restart.
What EVE answers while it's open joins at once, but never under the pointer
or what the arrows have lit: then it waits until they leave the submenu. The
first match stays lit as others join, so Enter picks the same.
"Places in Menus", in the map's options, is a field with a checkbox for each
kind and its types, all on at first. ESI doesn't tell a structure's services,
so there's nothing to filter by them. What's left out is told at the
submenu's end, "2 left out by Places in Menus", also with something typed. With
one character in the game, a system with nothing else has no submenu, and so
doesn't say it. A login that
doesn't allow the search is told at the end of the option's line.

An item with `›` is never an action: it opens its submenu, and that's all
it does. It does so on hover, once the pointer has been on it for a moment
(120 ms: passing by opens nothing), as in EVE, and with Right or Enter from
the keyboard, where Left or Esc closes it. Pressing it only opens it, at
once. The submenu stays open while the pointer goes to it diagonally, over
the items between, and the item it's of stays lit as long as it's open.
Only items without `›` act when pressed.

**Window menu.** What `⋮` in the header opens, left of `—` and `×`: a
context menu for the window itself, with the same looks and keys. Its top
left corner is at the `⋮`'s, 10 px left of the glyph's middle and 12 under
it, or as far left, and in a very low window up, as it takes to stay in the
window. The `⋮` stays lit
while it's open, and pressing it again closes it. Only the `⋮` opens it, or
Enter and Space on it: a right click on the header is for the desktop's
menu. It has these groups, with a divider between them. The order is
ours: EVE's own menus differ in it after the first.

1. **How the window looks**, each with an icon, worded by what a click does,
   as EVE does: "Enable Compact Mode", then "Disable Compact Mode". That's
   the only one we have. "Lock Window Size and Position" and "Collapse" are
   for later, first and last of the group as in EVE. Its "always above
   fullscreen views" and "Light Background" mean nothing for a window of
   the desktop, and are left out.
2. **The window's own settings**: what's for the whole list first, such as
   its order, then checkboxes for the parts of its rows, then submenus. Two
   to four choices are radio buttons, in a group of their own ("Newest
   First", "Newest Last"): a checkbox would name only one of them. The
   default is on top. A checkbox or a radio button leaves the menu open, as
   one often sets several and sees them change behind it.
   A group has a heading only if its items don't say what they're about, as
   "Icons" and "List" under EVE's "View Mode"; "Newest First" does, and only
   screen readers hear "Order" before it. A heading is as big as the items,
   in `text-secondary`, as the chat's ("Channel Settings"), not at header
   size as the Drones' one is.
3. **Actions** on what's in the window, with an icon if there's one for it
   elsewhere. The Intel Scanner has only these: "Close Other Scans", which
   keeps the one shown and is disabled with no other or while the options
   are shown, then "Close All Scans". They ask nothing and can't be undone,
   as a tab's `×`: a scan is read once and never kept. Without scans there's
   no `⋮`, and the keyboard goes to Paste.
4. **A dangerous one**, alone and last, with the `warning` icon ("Leave
   Fleet").

A group with nothing in it is left out, and its divider with it.

**In `⋮`, or next to the list?** `⋮` is for the window itself: its frame and
layout, what its rows are made of (pictures, the region, the channel), what
it does by itself, and actions on all of it. What's listed is chosen next to
the list: the search, the channel or the range, the filters. The test: if it
can make a row go away, it isn't in `⋮`. A filter that leaves something out
says so while its options are closed, as EVE's "Filter Active" and the count
over the funnel in Assets, and as Intel's "6 of 7 Sources" and the count
at its bottom.

An order with two choices is in `⋮`, which is ours: EVE sorts next to the
list. One with more is a dropdown in the toolbar, as in Assets. The map and
the Intel Scanner still have all of their options behind one button. A
setting is in one place, never both. In a window with tabs `⋮` has what the
open one can do, and is left out with a tab that can do nothing.

**What a window keeps.** A window opens as it was left, also after a restart:
its size (but About's), its tab, what's set in `⋮`, the channel or the range, the filters,
the order, the columns, and whether its options are shown. It's saved as it
changes, with no button for it. A new setting is saved from the start. What
isn't kept:

- **The search text**, as in EVE: a window that opens with an old search on
  looks empty for no reason. Intel keeps it from one tab to the other.
- **Where one was in what's shown**: how far it's scrolled, what's picked or
  open, and the map's place and zoom, which last until Dopamisk stops.
- **What wasn't chosen by hand**: a tab opened by a notification, a link or a
  command lasts until Dopamisk stops. Back and Forward are by hand.
- **The window's place on the screen**, but on Hyprland: elsewhere Wayland
  leaves it to the desktop. There a window opens again on its workspace, and
  a floating one at its place and size. `dopamisk restart` keeps every
  window's place, tiles too, on Hyprland and Sway.

A choice that isn't there now, as a channel no longer read, counts as none
until it's there again. One that leaves something out says so, as it may have
been made days ago: "Nothing from the sources you chose.", with "Show All
Sources"; "1 ship on grid, 49 more off grid".

**Tooltip.** `surface-tooltip`, title in `text`, details in
`text-secondary`, 8–12 px padding, no border. It shows at once, with
no delay. It never covers what it's about: it's placed by the element,
not by the pointer, 8 px above it, and stays put while the pointer
moves over it (`150325`). It's centred on it, or, on an element wider
than itself (a line of text, a cell, a field), starts where the element
does. With no room above, as at the window's top, it's below, as far.
It keeps 8 px from the window's visible sides, its shadow left out,
and goes by the part in sight of
an element that's scrolled half out. The `?`'s, from the keyboard, is
placed the same way; the dock's is 8 px beside the bar, level with its
item. In the gap, a triangle in `surface-tooltip`, 12 px at its base and
6 px high, points at the element: at its middle, or 12 px from its start
on one wider than the tooltip. It's on the tooltip's top edge when that's
below, on its side for the dock's, and never past the tooltip's ends when
a window's side pushed it. A tooltip with no room above or below, which
has to lie over its element, has none.

It's a few words, or none where the label already says it: an icon without a
label has its name. No sentence, unless somebody would do something wrong
without it. Numbers and lists are a line each. On a bar or a ring it lists the
parts, each with the square of its colour, its share and its amount, and on
what has several signs, each sign with what it's of: it doesn't explain them. What's left out and still matters is on the feature's
page on the site, and a screen reader hears a name for everything.

**List and table.** 22–24 px rows, column headers in `text-secondary`
with a small sort caret, hover `hover`, selection `selected`. Rows may be
tinted to mean something (standings). Numbers right aligned. A click
selects a row; a double-click or Enter opens it, if it leads somewhere.
Rows stay in their places while the pointer is over them, whatever
comes in meanwhile.
A name in a table that has a page of its own (the Scanner's pilots,
corporations and alliances) is a link in the colour of its cell, not in
`primary`: `text-strong` and underlined under the pointer, with "Red Corp on
zKillboard" as its tooltip. It's as wide as its text, and the rest of the
cell is the row's. A click opens it and doesn't select the row; the second
click of two does nothing. Only the selected row's links are tab stops,
after the table itself: the arrows go on to the same column of the next
row, and Enter on the table opens the row. The names in the totals beside it
are links for the mouse alone.

**Rows with pictures** (Mining) are 32 px, all of them in that table, with a
24 px picture: an ore with its grade in a badge at the bottom right, or a face with
a ring in `positive` while they mine, `act-on` when there's something to
act on.

**Several things in a cell** (the Scanner's ships) are up to five 22 px pictures, 2 px
apart, in a row that stays 24 px. One tooltip on the cell names them all, a line each.
Until a picture comes, a ship's icon has its place, and with pictures off in the map's
options the cell has the names.

**Details in a table.** A caret at the left of a row, or Enter, opens what's in it
in rows of the table's own height, on `surface-sunken`, indented to the name: where
the numbers are from, each part, and last what can be done, as buttons. The arrow
keys go from one row to the next and pass over the details. Folded by default.

**Pilots in a narrow window** (the Scanner, under 720 px): tickers in place of the names of
corporations and alliances, whole in their tooltips, and one tag, the worst, with "+2" for
the rest. The other columns stay and scroll sideways. The totals are in one line over the
table, a folding title with the alliances most fly for at its right end, as many as fit
whole; opened, they take a third of the window at most.

**Folding titles** (the Scanner's d-scan). The title of a group of rows has a caret before
it (`▸` closed, `▾` open) and the count after it, which is there when it's folded too:
"Celestials (38)". The rows line up with the title's words. A click anywhere on the title,
Enter or Space folds or opens it, and it stays that way for the next scan. What's always
there or adds little starts folded: Starbase, Stations, Stargates and Celestials, and in a
narrow window also Ships by Class, Drones and Wrecks.

**Shares.** How much is left or full, never by colour alone: the number is there too.
- **Ring** (66 px, 5.5 px thick): the share a window is about, in `primary` on a
  faint `text-strong`, from the top clockwise, with the percentage in it. One to a window.
- **Bar behind a row**: a gradient of `primary`, clear at the left, as wide as the
  share. Where it ends there's a mark at the top and the bottom only, for the row's
  numbers to stay readable over it.
- **Meter** (40 × 6 px) in a cell, left of its words; 2 px high on a card.
  `act-on` when it's to act on.
- **Split bar** (112 × 8 px) in a cell: what something is made of, its parts side by side
  with 1 px between them, always in the same order. Shades of `primary` for more or less of
  one thing (Group Size, the strongest for a pilot alone), or colours that mean the same on
  the map (Space). Its tooltip has a square, the share and the amount of each part, the
  largest first, and "<1%" for what's there but rounds to none.

**Numbers for a glance** are rounded ("~205M ISK", "~7.8k / 11.5k"), with "~" for an
estimate or a count and none for what's known. "6.6k+ / 11.5k" is the least there is:
what came in since, where nobody knows what was there before. Details have them whole, as
EVE shows them.

**A dash says why.** Where a number isn't known there's a "–" in `text-secondary`, and its
tooltip has the reason in a few words, or what to do about it. It has none of its own where
the row's tooltip tells. Where it only takes time, it says how
long instead, "in 3m".

**Mining** is read beside the game, so it's useful from 360 px on. From 1040 px the ores
and the miners are side by side, under it the miners come below. Beside the line between
them each has the padding of the window's edges, so that a row's bar ends before it and
nothing looks cut. Columns that don't fit go, those that matter least first: of the ores
the share, what was mined, then what's left in m³, and not ISK per m³ (where a full site is
known, what others mined, what the player's characters did, and then the share); of the miners the ship, what they mined, ISK/h, then what's in the hold in m³. The name and
how full the hold is always stay. Under 900 px the buttons are icons alone,
as the Intel Scanner's: the tabs need the room.

**In a low window** (Mining), as with many windows beside it, the numbers give way first:
where they'd take more than a third of what's under the tabs and the rows aren't all in
sight, they're in one line of 48 px, two under 600 px wide. That has a ring of 36 px and
each number with its title; the rest is in their tooltips, but an old scan is still said
under it. The ores and the miners share what's left by what they need, and each keeps
three rows, or all it has. Where even that doesn't fit, all that's under the tabs scrolls
as one, with one bar: no list scrolls in another, and a table's header stays at the top
for as long as its rows are there.

**When a scan was** is said in this order: how long ago and by whom, then when the first
one was, then what it doesn't have: "Scanned 10m ago by Ana Prime · First at 18:45 ·
2 ores were closed".

**Sessions** (Mining) are tabs, as the Intel Scanner's scans, eight at most. One is
called after its site, "HED-GP - ABC-123 - Large Veldspar Deposit", as the player set it
in Session Names; a part that isn't known goes with what sets it apart. Without a site,
"HED-GP 18:04" is where and when it began, in EVE time, "HED-GP Dec 25, 18:04" on
another day, and "New Session" while it's empty. A name typed by hand always wins. One
that ended is frozen. It says when it was, not how long ago, has no warnings and no
colours to act on, and its pace is the average. What the ships are now, such as their
holds, is in the newest one only.

**What's left of a full site** (Mining). Where it's known what the site holds when it's full,
that's what all is compared with, and not the first scan: the ring, the ores' shares and
bars, and what others mined, which then has what was gone before anybody scanned. The number
says so by itself, "~1.11B of 3.02B ISK", the second part in `header` and `text-secondary`,
or "of at least 499M ISK" where only the player's own scans tell. The title is "Ore Left"
in every case, and a site that nobody knows has no "of". The tooltip of the number and of
the ring is a summary of the whole site, as an ore's row has of its ore: the site's name,
then Left, Mined and By Others with their squares, only those there are. Where the full site
isn't known a last line says "Since the first scan". Amounts from before Catalyst only
count if three ores of the scan are exactly as in them, and none count if the scan has more
of an ore. What was in a closed group in every scan is left out of both sides.
The ores that are gone are in one row after the others, on `surface-sunken`: a caret, "4 ores
are gone", their names in `text-secondary`, and what others mined of them. A click anywhere
on it, or Enter or Space on the caret, opens it: then each has its own row, in
`text-secondary`, its picture grey and dimmed.

**Names, not explanations** (Mining). A title over a number says what it is, "Mined", "By
Others", in as few words at every width. The words are those a person would say: "Mining
hold was emptied", and not "It's empty: count from zero".

**A site scanned again** (Mining) goes on in its session. The ring then has three parts, as
it has with a full site known, clockwise, 2 px apart: what's left in `primary`, what the
player's characters mined in `mine`, and what others did in half `others`, a thin line, as
it's gone. The titles of all three numbers have a square of their colour, and the ores' rows
have the same: the bar of what's left, then one in `mine`, and the numbers of Mined and
Others in `mine` and `others`, or in `text` where the bar is under them or the row is lit
up, as they can't be read there. Of the bar itself only the end is seen then. It reads without the colours too: by the order, the gaps and
the thin line. A tooltip on an ore's row has its name and the same squares, "Left 42%,
2.05M m³", "Mined 1%, 33k m³", "By Others 57%, 2.79M m³", only those there are, and together
100%. Where the bar has no `mine` yet, Mined has no square, and no share if some of it was
mined before the first scan. A cell with a tooltip of its
own keeps that one. From the keyboard the arrow keys go from row to row for it, and a
screen reader says it as the row's name.
Others' numbers have a "~", and their tooltip says "as of the last scan": nobody can know
between two. Without room beside what's left, the three numbers are in a line under it.
A line under the tabs says once how it knows the site, with a `×`; if it can't know, its
left edge is orange and it asks, with "It's Another Site" and "Same Site", and nothing
is lost if nobody answers. With fewer than ten rocks left it doesn't ask, as long as
each may be one of the last scan's.

**What a full site holds** (Mining) can be corrected by the player. Where a scan could
tell something new and nothing was mined yet, the line under the tabs offers it, with
"Keep Them" and a `×` that ends it for that session. "Use as Full Site" in the tab's menu
does the same later on; if the site's name isn't known its submenu has those it can be,
with a search field from 10 on. The full site's tab has "Forget Scanned Amounts". Each says
in that line what it did, with **Undo**, for ten minutes.

**Sites** (Mining) is the first tab, always there, without a `×` or a menu. It lists
every site that's known, whoever told of it, and is what's open first unless a session
goes on. The rows are in groups, a system each, the nearest to one of the player's
characters first: its name, its security, and "3 jumps" in `text-secondary` or "2 of your
characters are here" in `primary`, on `surface-raised`. In it come those that are there,
the most ISK a m³ first, then those that come back, the next one first, and last what the
own scan doesn't have. A row has the site's picture (grey and dimmed if it's gone), its ID, what a
full one is worth, ISK per m³, how it is now and who knows of it, as on the map's card.
In a narrower window the ID goes first, then ISK per m³ and the full site: then "up to
3.02B" is where "Available" was. The titles go too, and in a low window as well. The
tooltip of the name has the rest.

One click opens a site, as there's nothing else to do with a row
(`Table::opens_at_once`): its session, or a full one. A right click, the Menu key or
Shift+F10 has the menu, also on a system. Only what was copied can be removed: with the
`×` that comes under the pointer and on the selected row, with Delete, or in the menu,
from one source or all of a system. What was copied or removed last is said in a line
at the bottom, with **Undo** and a `×`, for ten minutes. Rows don't change places under
the pointer.

A Probe Scanner copy that nobody knows the system of is asked about in a line under the
tabs, whichever is open, with the orange edge of a question: a field for the system, "Use"
and "Don't Use".

**A full site** (Mining), opened from the map or the Sites tab, has a tab with the `map` icon before its
name, always last, and there's only one. It's no session: the ring is empty and says "Full",
the title is "Full Site", the number is "up to 3.02B ISK", and beside it "When You're There"
says what to do. It can't be renamed, and its menu closes a tab, not a session. The first
scan or ore in that system takes its place.

**What the numbers are at** (Mining). One quiet choice for all of a session's ISK is in
`text-secondary` in line with the title of the first number, at its right: "Prices:
Compressed", with what's not usual after it, "Compressed, 90%". It has a caret, and opens
a line under the numbers with what to change. Its tooltip says "EVE's average, not Jita". A
number that couldn't be had as asked, and is at the other price, has a `*`, and so has the
choice, whose tooltip lists them: "* Raw price: Arkonor". Under 900 px, beside other numbers, "Prices:" goes
where there's more to say.

**Said and undone.** What Dopamisk took by itself, such as a copied hold, is said in a
line under the header with **Undo** at the right, for ten seconds; with the window
closed, on a quiet card. If it can't know whom it's about, that line asks, with a
dropdown and a way to say no: it never guesses.

**Emptying a hold** (Mining) takes one click and no question, as it can be undone. At the
right end of the miners' header is "Clear All", a link with an icon, 14 px, or the icon
alone where the table is under 580 px: it's for every hold in the list. One row has the icon
after its hold, there under the pointer and on the selected row; Delete does the same, and
it's in the row's menu, with the icon. It's a frame whose level goes down, never a `×`: that
closes or removes something, and the miner stays in the list. Nothing is ever added to another hold by it: where the ore went is for the player
to say, by copying that hold.

An unloading in a station is in the game's log, in how many stacks but not of what. If
that's as many as there are ores in the hold, or up to three more, the hold is empty and
the line says so, with **Undo**. Otherwise a line with the orange edge of a question asks,
"Ana Prime unloaded in a station. Clear the hold?", with one button. It goes after ten
minutes, and nothing is lost if nobody answers.

**An empty window** has a title and a line or two in its middle: what comes here by
itself, and what to do for it.

**Places and what's in them** (Assets). One list. A place is a band of
24 px, white 5% over the surface (`control-fill-neutral`), its text one
line across the columns: a caret (`▸` closed, `▾` open), the security
status in its colour, the name, then the rest after dashes ("Crucible - 3
Items - Route: 5 Jumps"). Ours adds its volume and value, in their columns.
What's in it is in rows under it, on the surface, in the columns named at
the top of the list: the name, then what's counted, to the right. These
are 42 px high, with a picture of 32 px before the name, from EVE's image
server: tech level and faction are in its corner. The room for it is there
before it comes, empty; where there's none, a plain 20 px icon in
`text-secondary` is, in `text` on a row that's lit up. Without pictures the
rows are 24 px. A ship has the 20 px portrait of whose it is before its
name, if it may be another character's, with their name as its tooltip; a
plain pilot stands in for one that can't be had. Column
names are in `text-secondary`. A button before the first closes all.
What's in a ship or a container is under it, 16 px further in, after a
caret. One that a search or a filter only shows for what's in it is in
`text-secondary`, and doesn't count itself: its volume and value, and so the
place's and the totals, are those of what was found in it. Its tooltip and a
screen reader say so. A click on a band or a caret opens or closes it. A place that's
pinned has a pin at its end, and stays first; hidden ones are under a
band of their own, at the end. Only the dropdown above the list sorts it:
places are sorted, not what's in them. When there's no room, a place's name
is cut off before what's counted. What a click on a place's menu did shows
over the bottom left of the list, beside where the pointer is, not at the
top right, where the toolbar is.

**Filtered count.** Where a search or a filter leaves something out, what's
left is counted in `positive`, at the bottom, with how many aren't shown:
"3 (47 filtered) Items". The totals after it are in `text-secondary`.

In Intel, where most of what comes is far away and always left out, the
count says how many of all are listed, in `text-secondary`: "5 of 49
Systems". Why the others aren't is in its tooltip, without what's zero: "4
hidden by Search, 34 farther than 9 jumps". With nothing left out it's "49
Systems", with no tooltip.

**A list of checkboxes** (Sources in Intel). A dropdown's field, which says
"All Sources" or "5 of 7 Sources", opens a list of checkboxes, each with its
icon, and at the right how many rows it has, or "3 filtered" in `positive`
when it's off. The first line, above a `divider`, is for **all** of them, in the
field's own words ("All Sources"): ticked when all are, with a dash in
`primary` when some are, and a press ticks all, or none if all were. A list of
one has no such line. With nothing ticked, the window says so, with a button
that brings all back ("No source is picked.", "Show All Sources"). Some are
under a heading that's
no checkbox ("Chat Channels"). It stays open while one ticks. The line
pointed at, or with the keyboard on it, has **Only This**, which leaves out
the others. What's new is ticked. A line may have others under it, indented
(Refineries in the map's Places in Menus), which it ticks and unticks
together: with only some of them on it has a dash in `primary`. Such a list
needs no icons. Where there are many under each (Kinds in Notifications) a
caret before the box shows them, and Right does. A **bell** at a line's end, in
`primary` if there's an alert for all of it and EVE Notifies You is on, leads to that alert ("Edit
Alert"), or to a new one for it ("New Alert"). Two words over the lines say
then what the boxes and the bells are for. Below a `divider`, a link, if there's one, leads to where
the things are set up, with notes in `text-secondary`: where else the choice
counts, and what can't be had, with why, a line each. It ends at the
window's edge and scrolls, with a scrollbar. The arrows go through the line for all, the lines
and the link, and Right to Only This and then the bell. A screen reader hears each.

**Filters.** The player's own, as EVE's "My filters", in a strip under
the toolbar. A funnel in the toolbar shows or hides it, with how many
are on over its corner, whether the strip is shown or not: its tooltip
names them. Each is a checkbox and a `⋮` with Edit and Remove, for a
pencil and a cross on each would be in the way of what's clicked all the
time; a right click and the Menu key open it as well, and its tooltip
has the conditions in words. By name, wrapping, four lines at most, or
two in a window under 560 px high: more scroll, with a scrollbar. A name
too long for the window is cut off, and then first in the tooltip. New
Filter is at the right, with a `?` on what several at once show. Nothing
is hidden by a filter that isn't said, which counts most when the window
opens with some on: which are on is kept with the filters, and whose
assets are shown is kept as well, but not what's in Search. The count is
green, and its tooltip has the names.

**Filter editor.** In the strip's place. A line per condition, dropdowns from
the general to the particular: what's compared ("Group"), how ("Is", left
out where there's one way only), and with what ("Asteroid", then "Ice"),
those the player has first; a cross at its right end removes it. "Add a
condition" under them adds the next. Below, "Match" with All or Any as radio
buttons, "Filter Name", and Cancel and Save, or Add Filter for a new one, with
what's missing in words beside them. The list shows what this filter alone
lets through, as it's made. Beyond half the window the conditions scroll;
in a window under 560 px high, or 840 if it's under 400 px wide, the form has
it for itself, over the count.
Its buttons are 32 px: it's part of a window, not a screen of its own.

**Numbers with a unit.** Where one can be in the billions, it's typed as text
without a spinner, short if one likes ("1.5b", "20m"). What was understood is
beside it in `text-secondary`, with its thousands apart and its unit, in a place it
always has.

**Messages.** Lines of 24 px, a compact row being one line, others with
4 px above and below and a `divider` between them. What a message is
about stands out in the text without boxes: a 14 px icon in
`text-secondary` before a name in `text-strong`, `primary` for systems.
In Intel a ship has its picture there, and a pilot their portrait and the
logos of their corporation and alliance, 2 px apart, then the flag,
the name, and both tickers in `text-secondary`, a size smaller. They're
28 px and make their lines as high, or 20 px in a compact row, which stays
24 px. Lines with them are 4 px apart where a message wraps, but for a
compact row's. Nothing moves when a picture comes: its place is there, with
the 14 px icon in it. Who a pilot flies for comes in one step, and may move
what's after it: the tickers take room, and an alliance they turn out not
to have gives its place up, as holes in a sentence look broken. So does a
flag, if there's nothing to know it by.
In Messages a pilot's portrait and name lead to their page on zKillboard,
and each logo and ticker to its corporation's or alliance's. They keep their
colours: the name is underlined under the pointer, a ticker in `text-strong`
as well. The tooltip says what it said before, then "Ana Prime on
zKillboard". Only the name is a tab stop. Who wrote a message is no link, nor
are the pilots in Systems, where a press picks the row.
Before a ship's picture is the symbol of its class, the map's, 16 px in
`text-strong` as its name, and its tooltip says the class in words. A class
players don't know has none. The symbol is always there, and so is the
tooltip. Until the picture is there, the map's unknown ship is in its place, in
`text-secondary`. Pictures are an option: without them the symbol alone is before the
name, and nothing for a class that has none. In Intel's Systems both are in the name's
colour: a friend's, or `text-secondary` once they're gone. A ship that was
lost has them before its link.
A link to a d-scan becomes what's in it, once its website was read: "21
ships:" is the link, then come the three ships there are most of, as other
ships, and "+6", whose tooltip has the rest. Until then, and if it can't be
read, the address stays. The line may grow once, when the scan comes.
A pilot's ship is on their row, after a `text-secondary` "·": "Ana Prime ·
Sabre", its symbol and picture as above. It has no row or place of its own
among the ships then, but it's counted as before. One only remembered from
an earlier report or watcher (Remember Ships For, in Intel's settings) is in
`text-secondary` with a "?" after its name, "Sabre?", as it isn't what this
report says. It counts nowhere: not in a crowd, a colour or an alert. Its
tooltip says its class, then "Not in this report: seen 3m ago in HED-GP",
or "here". What's gone, cleared or replaced, isn't given one. Messages
never show one: only what was said.
Messages has only what a source really said, never what Dopamisk worked
out. An intel watcher's changes are said: a line for each, never one for
each read, after its tower and the system: "3 hostiles in Local: Ana Prime
· Sabre, Bob Prime, +1", "4 hostiles in Local, 1 joined: " with whoever
came first, "1 left, 2 hostiles in Local: ", "1 left, 3 hostiles in Local, 1
joined: ", "No hostiles in Local any more", "Not read for 2 minutes". A line stays for its hour, whatever comes
after it. After a restart the last hour is there again, with its bells, and
nothing marks it as kept: what was seen stays seen, and no alert goes off. When
some are known to be reds or neutrals, the count says so: "1 red, 2
neutrals, 1 other in Local", by EVE's flags, or the website's until EVE
says, as the watcher's alerts do: the others are hostiles neither said
anything of. It follows EVE once it answers, so it may differ from the
alert's title, made before. The
count is in `negative`, as a report's, and the pilots and their ships are
drawn as on a report's line, symbols and pictures too. There's one whenever
who is in Local changes, whether an alert could go off for it or not, and at
the start for who is there already; the bell when an alert did. None is news by itself, as reads come every few seconds.
Words that ask for attention have a `warning` icon before them: they
aren't in `warning` themselves, which isn't readable in every theme.
"clr" and "clear" are "Clear" after a check, both in `positive`.
In a list of what's known now, how long ago comes first, right aligned:
in `text-strong` for a minute, then in `text-secondary`. What's older than
the rest of its row says so before it ("3m ago:"), and what's gone is in
`text-secondary` after a `positive` "Clear of", with no `warning` icon.
Kills are links after "Kill:", or a `negative` "Loss:" if it was a
friend's. A long list names a few and
counts the rest ("+5 ships").
Search finds what was meant too: a ship by its name in another language, and
pilots by who they fly for, from the start of a word of the corporation's or
the alliance's name, or its ticker. While names are asked for, an empty list
says so instead of "No message matches."

**Link.** In `primary`, underlined under the pointer. Names in a table, in a
message, on a map's card or below a notification's title keep their own colour. The second click of two
does nothing. A tab stop, but for those said to be for the mouse alone, the
focus ring along its edge. It leads to a web page or to something in
Dopamisk, and has a tooltip where its words don't say which. One that shows
more in place ("More Details", then "Hide Details") has a caret after it, down
while it's closed and up while it's open.

**Notification.** Dopamisk's own, over the game; the desktop's is always
called a "desktop notification". To the player ours is just the
"notification", never "Dopamisk's": that sounds like a second system of
alerts. What EVE tells a character is always "EVE's": "EVE notification",
"EVE notifies you". A card in `surface-popup` with a 1 px
`border-popup`, its bottom-right corner cut, and a 2 px `warning` bar
at its left. The title in `text-strong`, where it is and what was said in
`text`, three lines at most. A cross at its top right, 24 px wide,
dismisses it: `selected` under the pointer, for the card has `hover`
already. It stays while the pointer is on it. A click shows its
details in place: all that was said, then a line each for the rest, the
label in `text-secondary`, and buttons for what can be done. It then
stays until it's dismissed, while the other cards are cut down to a title
and a line. The intel report it's about has the same bar.
**Good news** mustn't look like a threat: its bar is `positive`. That's a system
clear again, a fight that's over, a structure back at full power or online. A clear
system's card says "Clear" after a check, both in `positive`, then in
`text-secondary` "No hostiles in Local", or only the pilot's name if it was said in a
channel, and the way there ends in the map's green ring. Which watcher or channel is in
its icon's tooltip. The desktop notification has a green check for its icon.
The card of hostiles there turns into it, in place, and its time starts anew; with
Good News off in Settings it goes instead. Nothing changes under the pointer. It's
only told where an alert told of the system, and once. Its sound is a sign, under half a
second and far quieter than an alert's, and silent for 5 seconds after one of those.

**Copy Intel** is for telling an intel channel of a threat the player's own clients
saw. It's only on notifications of who's in Local or on the overview, and their details: not on
what somebody reported already. It puts a line on the clipboard, for the player to paste.
It's a 24 px button with the `copy` icon, at the right of the count's line, so no card gets
taller for it, and it's on cards cut to two lines too. Where there's no room, the
pilots' worst tag goes first. The line has two spaces between things, as the game leaves
after a link: "HED-GP  Jane Example  Loki  Ana Prime  +1". It names five pilots at most, each
with their ship if it's known, and counts the rest. Until names are known it's
"HED-GP  3 hostiles" for Local and "HED-GP  2 on grid" for the overview, where it isn't
known who's hostile. Friends, the player's own characters and rats are never named in it, and
once there are names, what couldn't be read isn't counted. Until then the overview's number
can have friends in it, and rats that weren't told apart, and Local's a friend whose flag has
a hostile colour, such as a suspect. Names that come after the click change nothing on the
clipboard, and another click copies them too. With only friends or only rats there's no button.

**Rats** is a tick under "Something New on the Overview", for each alert, and on at
first. Without it, an overview with nothing new but rats is quiet, and whatever can't
be read as a rat for sure alerts: an alert too many is better than a pilot missed. That
needs EVE in English at 100% UI Scaling, with the Name and Type columns, which its
tooltip says in a few words; while nothing can be read, a red line under the tick says
that rats alert as well. Once the overview is read, the card says how many rats there
are, in `text-secondary` after the pilots: "1 pilot" then "3 rats", or "3 rats" alone.
Without Look Up Who They Are it's one text in `text-strong`, "1 pilot, 3 rats".

**The sound of an alert** is a row: the sound, its volume with a 96 px slider and the percent,
and Try It. What several things can set off has a row for each that's ticked, in the order of the
ticks, under "Sounds"; with one it's called "Sound". A volume nobody touched is in
`text-secondary` and follows the one for all alerts; once moved it's in `text`, with an arrow
back after it, whose room is always kept. With "No Sound" the volume and Try It are disabled.
"Chosen File" has the path and its button in a row below. Where the label and the controls
don't fit beside each other, the label is above them. Intel, a chat, intel watchers and what
EVE notifies of have one sound for all of theirs.

**Sovereignty Is Contested.** Its card has the system and how far it is, as intel has,
then how it stands: before the start the time in EVE time, during the fight the bar with both
sides' scores and the command nodes each needs, as on the map's card, and at the end the
last score that was seen. The last line is the defender, "Sample Coalition defends". The title
is of when it was told and stays so. Several that happen at once are one alert, with a line for
each, three at most. EVE doesn't tell who attacks or who won: no text may say it, or look as
if it did. Without the defender's name there's no line for it.

**Tackled.** The notification of a character who's held, the one that must not be
missed, yet as calm as the others: it has their frame, width and place, and the
system and its security at the left of its header, where they have them. Four things
tell it apart: the bar at its left is `alarm`, the same red in every theme,
"TACKLED" is in that red and bold at the right, with for how long, the portrait has a
ring of it, and "held by" is in it. A sound and the red edge of the screen, for 3
seconds, go with it. Then the ships and tickers in a line, what to do under a rule,
five lines at the most, and the buttons: "Copy for Fleet", the primary one, "Copy for
Discord", and an icon that brings the client to the front, not there if it is. A
button says "Copied" in its own place. With several texts for Discord, an arrow after
the two lists the others by name under them, in place, and "Edit Texts"; the buttons
then go without their icons, for the room. It's nearest the edge of the screen, outside
the count of the others, which have two lines while it's there. What isn't known
leaves no gap; without a system, "TACKLED" is at the left. It never blinks.

- **Quiet**, a minute after the last attempt: bar and ring at half strength,
  "scrambled by" and "last 1m 20s ago" in grey, no steps. It never says that they're
  free: only "Got away", if they jumped, and bar and ring are `positive` then.
- **Closed** by its cross, the sound and the red edge go with it. It comes back only for
  a new tackle: another player's, one after a minute without any, or one behind the
  gate they jumped through.
- **Another one held** has the header, the names and the buttons, and grows once the
  first is gone. The first keeps its place, and while the pointer is on the cards so do
  all of them, with their lines and steps: whoever's caught then comes after them, for
  no button to become another's under the pointer.
- **A rat's** is the header and the names in `act-on`, without buttons, sound
  or red edge. What may be a player is one.
- **In a system's intel**, on the map's card or open in the list of systems, a line
  says who's held and by whom, with the two buttons under it, for an hour.
- **In the Intel Scanner**, a d-scan copied while one of them is held has the same in a
  line under the tabs, which pushes the scan down and belongs to it: a block of
  `alarm` with "TACKLED" in black, then both ships at 24 px with the names, the
  system and for how long, on a ground of that red that fades to the right; under it who
  copied the scan, or the link once there is one; then the same two buttons and a close
  button. Under 900 px the buttons are below the words. In the list, the ship that holds
  them has a 2 px edge and a faint ground of the red, with "holds Mia Hart"; of several of
  its type, "like the one that holds Mia Hart", in the room of the class. It turns quiet
  as the notification does, without its ground and mark.

One of Dopamisk's own that asks for one thing, such as logging in to a
website again, has that button on the card itself, and a click anywhere on
the card does it and dismisses the card: its details would add nothing.

A **quiet one** needs nothing done, such as a hold that's nearly full: the same frame,
with a `primary` bar at its left. It's past the others, and there's only ever one: what
comes meanwhile is added to it, and it then stays as long as if it had just come. A press on
it does nothing, so it isn't lit under the pointer; its cross is only there then.

- The title says it all: "Ana Prime's hold is nearly full", "2 holds are nearly full",
  "1 hold is full, 1 nearly". Under a line is whose they are.
- A pilot has a line of 24 px: their portrait in a 2 px ring (20 px and the ring, as in the
  Mining window; a person until it's there), their name if the title hasn't it, their ship
  with its picture, and at its right, in `text-secondary`, the ore that takes most of the
  room, "Kylixium +2" if that's less than half. Under it, 18 px high, a thin meter, the
  percent, and the m³ in `text-secondary`.
- From three pilots on, each has one line, with a short meter and the percent; from seven on,
  five of them and "+2 more".
- A mining crystal that's destroyed is on the same card, under the holds: "Ana Prime's mining
  crystal is destroyed", or "3 mining crystals are destroyed" and whose each is, with the
  crystal's picture, its name without "Mining Crystal", and the module it was in.
- Asteroids that are depleted come last on it: "Ana Prime depleted an asteroid", or "An asteroid
  is depleted" if several characters were on it, or "2 asteroids are depleted". Under it is a
  line for each character, once, with the module. EVE doesn't say which asteroid it was: what
  comes within 30 s of the last is the same one. It only adds its line, without a sound, and the
  card doesn't come back or stay longer for it.
- The numbers go on while it's there. Once a hold is full, its ring, meter and percent are
  `act-on`, and so is the card's bar. One that was emptied goes.

About intel or a kill, it's drawn as the map's card for new intel (see Map),
with the same rows, and smaller: read in a second, in a fight.

- How far it is from which character faces the system's name, in
  `text-strong`: it's why it interrupts. Under it how many there are, then
  camps and bubbles after a `warning` icon, and the worst tag last.
- **The way there is before how far it is**, on the same line, drawn as
  the map draws it. It reads from the character to the danger: their
  portrait, 16 px in a 2 px `primary` ring, a dot for each system on the
  shortest way through gates (6 px, the map's quiet grey, gates of 1.5 px
  between), and the system's intel ring last. It ends 8 px before the
  words, so that it grows to the left and the name doesn't move. With the
  portrait there the words are short, "4 jumps", and its tooltip says "4
  jumps from Ana Prime"; without it, the plain pilot is there and the
  words say from whom as well, cut at their end if the way leaves no room.
  A system an alert is near is a dot in a `text` ring, and the words name
  it. A system on the way with intel of its own has its ring, in its age
  colour, so a threat between the character and there shows; with intel
  where the character is, the portrait is in its ring. In the same system
  the portrait is in the system's ring, and the words say "In Ana Prime's
  system". The system it's about keeps its ring when what was said there
  is gone by now, but has none, as on the map, once only friends turn out
  to be there. Up to six jumps each system is a dot. Past that two stay at
  each end and the middle folds into how many jumps it hides, in
  `text-secondary`, after the worst ring in it; with less room fewer dots
  stay, before "4 jumps" is cut. Pointing at a dot names its system and
  how old its intel is ("SV5-8N, reported 2m ago"), at the fold "7 more
  jumps". Without a way through gates the words alone say it: "4 jumps
  from Ana Prime". It adds nothing to the card's height.
- Five rows at most, so that four cards fit: what was lost, two pilots,
  two ships or the gate they're at (three of a kind, when that's all
  there are). Those the alert names come first and are never left out. The
  last row says what is, by kind: "+12 pilots, +1 ship". No ages: all was
  said at once.
- With friends there, how many is at the right of how many hostiles there
  are. If only friends turn out to be, it says so where the hostiles were.
- Its height is settled when it comes. What's found out later fills
  places that are there, and the worst pilots move up only while the
  pointer is elsewhere. Unknown is `?`.
- A click is for the whole card. In its details each pilot and ship is
  there, and leads to its page on zKillboard.
- The map's options for tags and for pictures count here too.

About who was seen in Local or on grid, it's the same card. Where it was
seen is in place of how far it is ("In Local", "On grid with" a
character). It comes at once with how many there are, or how many entries,
in words, and fills in as names and ships are found, if they're looked
up. It may grow then, when the pointer isn't on one: who they are is worth
more than cards that keep still. There's one card for each system's Local, and one for each character's grid,
which then starts its time anew. Those who weren't there before come
first; nothing more marks them. On grid they're "pilots", as they may be
friends.

About what an intel watcher saw, it's the same card, with the tower before
the count and "in Local" after it, and ", 2 joined" when some came where
others were: they're the first rows. A system clear again, or one the
watcher can't see any more, has words in place of the count ("No hostiles
in Local"). The watcher's name is only in the tower's tooltip and in the
details. The bell of an alert that went off is on the watcher's line in
Messages (see below), not on the map or in Systems, which show the
watcher's Local as it is now.

About what EVE notifies of, it's words: what happened to what, and in
which system, is the title ("Under attack: Astrahus in HED-GP"). How long ago
comes first under it, before how far it is, as it's minutes old when it
comes; from two days on it's in days. These come several at once: three
cards at most, the last of which counts the rest ("5 more from EVE"), with
one sound. They never put another card away, but wait until there's room. The one
that counts isn't a look at the rest: they stay new in Intel.
One that Try It shows comes at once, and says so in its title: "Example:" if it's made up,
"Shown again:" if it was real.

**Tree.** Chevron, folder icon, label. Children indented 16 px.

**Dialog.** Icon + question as title ("Join Fleet?"), body in `text`,
then a row of buttons at the bottom, the safe choice as the
primary. It's over the window it's about, which is dimmed, in
`surface-popup` with a 1 px `border-popup`. The keyboard stays in it, and
Escape is Cancel.

**Unsaved changes.** Changes to EVE's own files wait for Save, and stay as
they are while one goes to another page, tab, account or character. Only
closing Settings or quitting asks: "Save Your Changes?", with what each page
has, then Save All, Discard and Cancel. While an EVE client runs, it says why
Save All is disabled. If saving fails, Settings stays open on the tab that
says why. Each page ends in the same row: "3 changes, on Miners." or "No
changes." at the left, and Discard, then Save, at the right.

**Help.** A small round `?` icon next to a header opens a tooltip with
the long explanation, on hover or when it takes keyboard focus (it's
a tab stop, with the focus ring). In a section's bar it's in `text`, as
`text-secondary` is too faint there. Beside a control in a form row it
comes after the control it explains, before a button of the row, and rows
without one keep its room, so that the rows end on one edge. In its place,
a warning sign in
`negative` says that something can't work, where the reason is too long
to be written there: the tooltip has it, and a link next to it what helps.

**Beta.** A feature that works, but not everywhere yet, has "Beta" after
its name, before the `?`: at detail size in `text-secondary`, 18 px high
in a 1 px `border-control`, square and not filled, as it's no button. The
help starts with what it does and ends with what it can't do yet. It goes
once it can.

**Cut-off text.** One line that doesn't fit ends in "…" and shows all
of it in a tooltip. Text that fits gets no tooltip repeating it. A
control's own value (a dropdown's, say) is left as it is.

**Preview box.** What an action will do (a sync plan, a diff): a box in
`surface-sunken` with a 1 px `border-field`, the lines dense inside,
scrolling past a few hundred pixels. Lines under another are indented
with padding, never with spaces.

**List with fields.** Things the user added, each with a control of its
own (intel channels and their regions): a box as the preview box's, with
column headers in `text-secondary` and the names in `text-strong`. What
adds one is a section of its own under it ("Add a Channel"), never a row
of the list.

**Wide choice.** One of a few, each needing a line of explanation, alone
on its page or under the offer of a first one; elsewhere use radio
buttons. Buttons across the whole width,
8 px apart, 12 px inside, each with its bottom-right corner cut: a 24 px
icon, the name at body size in `text-strong`, a line at detail size in
`text`. Fill, hover, pressed and focus as a button's. Picking one goes on.
The one picked before is filled with `selected`, its border
`border-primary`.

**Step by step.** Making something that takes several choices, such as
an alert (for what to do elsewhere, see Steps). The steps are in a strip
at the top, as tabs with a number: one can go to any whose earlier ones
are complete. What's made so far is a sentence on `surface-header` just
above the buttons, where it moves nothing as it grows; in a window under
560 px high it scrolls with the step. The buttons are Cancel, Back and
Continue, with what this step still needs in words at their left, or on
a line of its own over them in a narrow window; the last one says what
it does ("Add Alert"). A step where picking goes on has only Cancel.
Ctrl+Enter presses the main one from anywhere, and its tooltip says so.
A step starts at its top, with the focus on the first control under its
header, or on what was picked before. Going back loses nothing, by the
button as by the mouse: each step is a place (see Back and Forward), and
the button Back is never a step forward in that. What's known from where it was opened is filled in, and its
steps are passed over. Changing the thing later is a single page with
the same parts, under a heading that says what it is.
A setting that isn't the thing's own but is needed for it can be in a
step, where one finds out it's missing. It's kept with the thing, and
undone by Cancel, unless it has a button of its own that says it's
applied: that one saves at once.

**A box over the game.** To show Dopamisk where something is in EVE's
window (a region), a box opens over the client, with its own buttons.
The window says meanwhile what to drag it over, and has the same buttons
where the one that opened it was: Apply Region and Close the Box, not
"Cancel", which a form has for itself. The focus goes to the first, and back
after. A form waits for it, and leaving the screen closes it. The box
shows what it finds while it's open; what each client shows afterwards
is on the screen that has the setup.

**Setup that's on another tab.** Where it's used, a form says what's
set up in one line of `text-secondary`, with a link to that tab
("Change in Intel Settings"). Only what has to be put right is in `negative`,
in one line for all characters. What's missing altogether is set in
place, so that the form can be finished.

**Steps.** What the user has to do elsewhere (a userscript in the browser):
numbered lines under a group header, each with its button at its right,
then a spinner with what Dopamisk waits for. Once it came, what it was takes
the steps' place. The form has the screen for itself, with Cancel and Save
under it, always in sight. What was found by itself is behind a button
("Change Columns"), open only if something wasn't found.

**Busy.** A button that copies or makes something says so itself (see "A
button says what it did"). For any other job, a spinner and what it does show over the
top right of the screen, without moving anything, and the buttons that
wait for it grey out. A job over within 150 ms shows neither: the
screen would only flicker. A job that leads straight to another keeps
them as they are, and what a job replaces stays until it's done. What
came of it shows in the same place: for a few seconds if it went well,
until the next action if not.
A job that waits for the player somewhere else, such as a login in the
browser, says what to do there under the header of the section it was
started from, with a button to cancel it.

## Back and Forward

Every window remembers where one has been in it, as EVE does for what
one looks up in its information window. The mouse's side buttons go back
and forward, anywhere in the window, and so do Alt+Left and Alt+Right.
There are no arrows for it: they'd be clutter. Only Opportunities has « and »,
as the game's window does, and a contract's page. A side button that switches
EVE clients does only that, and so do the keys if they're a shortcut.

- A **step** is going somewhere, whatever led there: another tab of
  the settings, a form that takes the whole room, a step of it, a tab, a
  system picked on the map. What one does in a place isn't one: ticks,
  typing, sorting, filters, scrolling, zooming, cards that open by
  themselves, what opens in a list. Nor is what moves by itself, such as the
  map following the character followed.
- Back returns to the place as it was: how far it was scrolled, what had
  the focus, what was typed in a form. Two start at their top instead: a
  step of a form (see Step by step), and Intel's lists, which are new each
  time.
- Going somewhere new after Back drops what was ahead.
- With nowhere to go, nothing happens. Back never closes a window, and
  a window that's opened again starts anew.
- What's gone meanwhile is skipped: an alert that was removed, a tab
  that was closed, a form that was saved or cancelled.
- With a dropdown or a menu open, or a key binding being recorded, the
  keys are for that, and a press beside it only closes it.

**Nothing is saved by going back, and nothing is lost.** A form that's
left, by Back, a tab or a link, stays as it is. If it has changes, they
wait even when no step leads to them any more: a line that stays above
the list says "You have an alert that isn't saved.", or "You have changes
to an alert that aren't saved.", with a link, "Go Back to It". Opening
the same one again opens it with them. One form waits at a time: it ends
with Save or Cancel, or when something is changed in another form. What
a form is doing goes on when it's left, such as waiting for a page; while
it's being saved, Back stays. A field of a setting is saved when it's
left, by Back as by anything else.

| Window | Its places |
|---|---|
| Dopamisk, About | one: nothing to go back to |
| Settings | each tab; in EVE each page, not who is picked; in Alerts the list, a form, the steps of a new one; in Intel the tab and the form of a watcher; in Mining the tab and the form of a website |
| Map | a tab with the system picked, or none; for Nearby also what it's around |
| Intel Scanner | each scan, also one that opens by a copy; the options |
| Intel | Messages, and the messages of one system |
| Mining | Sites, each session, and the site opened from the map |
| Opportunities | each shelf of the rail, on either tab, and each project |
| Contracts | the list, and each contract |
| Assets, Notifications | one: nothing to go back to |

The dock and the popups of alerts aren't windows one goes around in.

## Preview Layout

Settings > Display draws the monitors with a tile for each preview,
to drag.

- **Canvas**: `map-background` in a `border-field` frame, right under the
  toolbar, as high as what it shows needs: 240 to 440 px. **Whole Monitor**, or
  **Fit to Previews**, which shows only where the previews are. The − and +
  buttons zoom on what's picked, or on all of them, and Ctrl+scroll at the
  pointer; then the middle mouse button moves the view, or Space and the left
  one, with a hand for a pointer. The monitor's
  name and size are at the right of the toolbar, or its size alone, or
  neither, as there's room; or on each monitor if several are drawn. With
  one column, the previews' settings go under it instead of beside it. No live
  pictures are taken while it's scrolled out of view.
- **Tile**: the client's live picture, or its portrait where the desktop
  doesn't give one; the name on `surface-tooltip` along the bottom; its number
  in the cycle order in the top left corner on `primary-fill`, none for one
  that's not in it. Its edge is `positive` while its client runs. Picked, it's
  as the active client's preview in the game: the name in the map's dark
  colour on `primary`, and a 2 px `border-primary` edge. Under the pointer, a
  step between: the name in `text-strong` on `primary-hover`. Whoever is at
  its place has a face in a row under it, also one alone. Faces are as big on
  every tile, a third of its width at most, 12 to 24 px, as an account has
  three characters. A row ends 8 px before its tile does, to be told from the
  next one's: where 12 px faces don't fit so, they're over each other in part,
  the one running on top. It's over the tile where it'd cover another or leave
  the monitor, and on it where neither has room, but for one alone whose
  portrait is there already. The one running has a `positive` ring.
- **Stack**: characters of one account at one place. The edges of up to two
  more tiles show behind the first, and a face can be dragged out of its row.
  Alts up to 16 px apart are a stack too. It shows who runs, or else the main,
  or else the first. Characters of different accounts can overlap, but never
  stack: those running are over the others, and another click on the one
  picked picks the next under it.
- **Several**: Ctrl+click picks one more, or one less. A drag that begins
  beside the previews draws a box, `primary` with 15% of it inside, and picks
  all it touches; with Ctrl, those picked before stay so. Each looks picked. A
  drag of one moves them all, as far from each other as they were; a click on
  one picks it alone. What's under the canvas says "3 previews", who they are,
  and X and Y of their top left corner.
- **Dragging**: a press is a drag after 4 px. The middle of the monitor has a
  line each way, in `border-control`. Within 8 px, edges snap to the other
  previews, to the monitor and to its middle, and the middle of what's dragged to
  the monitor's, with a `primary` line; several snap by the box around them. Alt
  places freely. Beside it, its position; over a tile of the same account,
  "Stack with …", for one place only. Escape puts it back.
- **Cycle order**: a line says which way Forward goes, over a turn for each
  place: its number, who the tile shows, and the rest of the stack, small, under
  them. It can't be clicked while it follows the layout; one's own can be
  dragged. What's picked on the canvas isn't lit in it.
- Changes apply at once, in the game too, and **Undo** takes them back one by
  one. A slider's changes, or the arrow keys' for one tile, are one step.
- **Keyboard**: each tile is a stop. Enter picks it, Ctrl+Enter adds it or
  takes it out, Ctrl+A picks all and Escape none. The arrows move what's picked by
  a pixel, by 10 with Shift. X and Y take numbers, and buttons split and stack.

**Commander's mark.** Who commands in a fleet has chevrons, points up: one for
a squad commander, two for a wing commander, three for the fleet commander. They
are drawn by us after EVE's, 12 px wide and flat, in EVE's yellow (`#ffe02e`)
unless the player chose another. A dark edge of 1.2 px, or a white one around a
dark colour, keeps them seen on the active client's name bar, whatever the
theme's accent. They're at the right end of the name bar, 5 px from its edge,
and of the character's row in the client list; a name that's too long ends
before them. A tile of the layout has the mark of the character it shows, so
a stack's is that of the one in front. It says nothing of members, nor of who
is a fleet's boss, which isn't who commands. The colours to choose from leave
out those a preview has for something else: the blue of the active client in
Photon, EVE's default, or the red of it in `theme = "dopamisk"`, and
`positive` for one that runs. In another theme the active client's can be any
colour: there the edge tells the mark from it.

**A setting that needs a login.** While no login allows what Mark Fleet
Commanders needs, its checkbox is disabled and looks off, with why in its
tooltip, a line for what's missing ("Needs a new login with EVE.") and a link to
EVE Login on Characters; what depends on it is hidden. What the player chose is
kept, so it comes back by itself with the login. Once some logins allow it, it
works, and the line counts the rest ("4 of 6 characters need a new login."),
their names in its tooltip. With all of them there's no line. On Characters, who
has to log in again says so under their name.

## Place of the Notifications

On Screen, in Settings > Alerts, draws the monitor that Dopamisk's own
notifications show on, to be dragged there.

- **Canvas**: as Preview Layout's, for one monitor. With "EVE's Monitor" it's
  the one that EVE is on now, and follows it, but for while they're dragged. Its
  name and size are at the right of Snap.
- **The notifications**: the first one in `primary`, and up to three after it,
  each fainter, on the side where they'd come: down from a high place, up from a
  low one, as many as there's room for. No words say so. Their fill has 60% of
  their ink, 80% under the pointer, and all of it from the moment the mouse goes
  down until it's let go.
- **The previews** on that monitor are boxes in `surface-raised` with a faint
  edge, without names or pictures. None are drawn while they're off.
- **Dragging** is of the first one, and goes anywhere. It's kept as the nearest
  corner and how far it is from it, so that it's as far from the same corner on
  another monitor; in the middle from left to right, it's Top or Bottom. It
  snaps, with the same lines and Alt, to the previews, the edges and the middle.
  Beside it is where it is ("Top Right, 24, 80"). Place and Distance follow.
  Escape puts it back. Dropped, one shows there for real.
- **Bars and docks** keep their room: the edges are theirs where the desktop says
  how much they take (Hyprland, Sway). Elsewhere (KDE Plasma) Snap's help says
  that it doesn't.
- **Keyboard**: they're one stop. The arrows move them by a pixel, or by 10 with
  Shift, and Enter or Space shows one there, as Try It does. Place and Distance
  do all that dragging does, up to what the monitor has room for. A distance set
  for a bigger monitor stays as it is until another is typed.

## Friends and Hostiles

Who's with the player and who isn't, the same wherever pilots and ships
are shown. A friend is who EVE flags as one: in the same corporation or
alliance, or of good standing with the player, their corporation or
alliance.

- **The flag is EVE's**, in its colours and with its sign, before the
  name: a star, a plus, an equals sign or a minus. 12 px, in a place of
  14 px, with a lighter edge as the dark ones are lost on our surfaces.
  The sign tells it without the colour: the plus, the equals sign and the
  minus are on whole pixels, and white has at least 3 to 1 on the colour.
  It isn't text, so it needs no 4.5, which EVE's yellow misses.
- **Its colours are those of the main's overview**, read from EVE's
  settings as the theme is, at the 75% the client draws them with. One
  that's off, grey or black there has EVE's own colour, as here a flag is
  always to be seen; no standing, which EVE itself has in grey, is yellow.
  All flags have EVE's own colours without a main, if its settings can't be
  found or read, and if it isn't known which account it's on and the
  accounts differ.
- **Nobody is a friend for lack of knowing.** Somebody we know nothing of
  has no flag, and counts as hostile. So do "+5", and a ship nobody said
  whose it is: with friends there it has a grey `?`, and its tooltip says
  why.
- **A friend's name is in `friend`**, and so is "2 friendly"; how many
  hostiles there are is in `negative`. With friends alone it's "Only
  friends", but not with a camp, bubbles or a friend's loss: that's said
  instead. Where there's no flag, the words say it: "Tess Arkin
  (friendly)".
- **Where it would be too much,** colour is left out: in the Scanner the
  flag alone tells. What's gone is grey, friends too. Messages show a
  message as it was written, but for "clr" and the tickers: its pilots have
  their flags, and its ships none.
- **Hostiles come first**, and tags and danger are theirs: a friend's are
  only in the details.
- **Nothing moves when it's found out.** The flag has its place from the
  start, and a card its height. A message is a sentence: see Messages.
- **Copy as Image shows none of it**, nor an order that would tell: who's
  a friend is the player's own business.

## Pilots' Tags

What zKillboard tags a pilot with, in the Scanner, the map's cards and
Intel, by its own rules and never ours: who clicks on a pilot finds the same
there. One table in the code has them, with where they're from
(`src/pilots/tags.rs`).

- **White on zKillboard's colour, the same in every theme**: it's a code
  people know, not a part of the theme. 18 px high, with a 1 px edge in
  the same hue but lighter, as its dark red is lost on our surfaces.
- Red for Awox, Ganker and Bait High; orange for FC and Bait Medium; grey
  for Bait Low; a colour each for Cyno, Blops, Logi, Capital, Super,
  Titan and Rookie.
- **Its words in our case**, "Blops", "Logi", with its number where
  there's room: "Cyno (4)", "FC (High)". On the map only the word, and
  "Cap" and "Awox" for short.
- **The greatest threat first**: what can bring a fleet (Cyno, Titan,
  Super, Blops, Capital), then Bait, FC, Ganker, Logi, Awox, Rookie. Who
  shoots their own side is no news to another, so Awox comes late and,
  like Rookie, never stands for a whole system. Of Capital, Super and
  Titan only the biggest is shown, and of the three kinds of Awox the
  closest.
- The tooltip has all of them, with what they mean, the number and the
  time it covers. On the map that's also where Bait's level is in words.
- In a table, those there's room for, then "+2". **Copy as Image** writes
  them as plain text, like the rest of the picture.

## Map

Black background. Systems are discs, and gates lines in the colours of
the two systems they join: see Map colours. Gates out of the
constellation or the region are dashed, and dimmer. System
names are small `text`, followed by the security status in its security
colour; a name that has no room isn't shown until there is some. Colour
on a system means data (security, jumps, kills, our characters), never
decoration, and a legend says what; a system with nothing to say is a
quiet grey (`#878787`). The legend can be switched off; when the numbers
for the colours can't be had, that's still said in its place. Our own
choices, not taken from EVE: our characters' systems have a ring in the
theme accent, and those with intel a glow in red, orange or brown by its
age, green once reported clear. Busy systems are yellow and orange too,
so intel is told by its shape: the glow is in a ring, 2 px wide until
it's five minutes old and 1 px after, with 2 px of nothing around it that
cuts gates off. Friends alone have none: a ring asks to look out. From afar, where systems touch, the rings go over all of
them, the last reported on top, and the names of regions move off them if
there's room near. In the legend intel is such a ring, and what systems
are coloured by a disc.

**A tower by a system's name** says that an intel watcher watches it: the
watchers' own icon, 14 px after the security status, told by its shape
before its colour:

| Tower | Means | Colour |
|---|---|---|
| Its eye open, nothing in it | no hostile in Local now | `text` |
| Its eye full | hostiles in Local now; the line below says how many | as the intel |
| Crossed out, the slash cut into it | unknown, never clear: Local wasn't read for a minute, the watcher doesn't tell of it any more, or somebody was reported since it was read empty | `text-secondary` |

Not in `positive`: most watched systems are empty most of the time, and the
one with hostiles has to be the only one in colour; the card says "No
hostiles" in words. Nothing else marks a watched system, no ring: a ring
asks to look out.

Where the name has no room the tower stays alone, close under its system.
On all of New Eden from afar there are none alone, as they'd cover the
regions' names: hostiles have their ring there, and a system whose name
is shown keeps its tower. The short card of a watched system is always the
wide one, and both its cards have a line more: the tower, when Local was
read, and at the right in `text-secondary` the watcher's name, then on
the card a bare bell that turns alerts for what it sees there on or off
at once: the bell, or the bell crossed out, as they are now. Its name
says what a click does ("Turn Off Alerts for HED-GP"), and the tooltip's
second line how it is. A watched system's line in Intel's Systems ends
with the same bell, crossed out always, but the bell itself only on the
row pointed at or with the keyboard in it: elsewhere in that list a bell
says an alert asked for the row. Pressing it doesn't press the row. Without
intel it says "No hostiles" in `positive`, or "Unknown". Reads come every
few seconds, so they open no card by themselves. Once the read is old, those
it named stay on its line with its age, also when somebody else is reported
there.

**Hostiles in the player's own Local**, as Threats counts them, show like
those of a watched system: the tower with its eye full, and on the card
"In Local now, read 5s ago" with the shield and "Threats", without a bell. A
watcher that sees hostiles there too has the line, with its name and bell. In
the legend, with no watched system there, its tower is "Hostiles in Local".
A card opens when they come, not at each reading. Own Local only adds to
what was reported: the list may be scrolled or partly covered, so nobody is
taken away by it, and one without hostiles has no tower and doesn't say
"clear". Once it isn't read any more, who was seen ages like other intel.

**A wormhole somebody reported** stays on the map long after its report has
run out: for a day, or what Keep Wormholes For says in Intel's settings,
over a restart too. It's not a hostile, so it has no ring and counts in no
crowd.

- **Its mark** is a small pinwheel, our own drawing in the spirit of the
  one in EVE's overview, 14 px after the security status and the tower, then
  how old the report is in `text-secondary`: "2m", "6h". It has a violet of
  its own (`#b79bff`), the same in every theme, which no other mark has.
- **It fades with age**: whole for two hours, 80 % until eight, 62 % after.
  The age says the same in words.
- **From afar** on a region's map the mark is alone, close under its system,
  as a tower is. On all of New Eden the name of a region says how many it
  has, with one mark: a mark for each would hide the map.
- **It ends** when its time is over, or when somebody says that it's closed:
  "wh closed", "rolled", "collapsed", "gone". "Clear" doesn't end it. A new
  report starts its time again. One only spoken of ("wh guys on gate",
  "wh?") doesn't count at all.
- **Nobody edits it**: what the map shows comes from intel, the game or
  other data, never from a mark made by hand.
- **Reported before Dopamisk was started**, it's there too: the channels are
  read back for as long as wormholes are kept. Of what's older than an hour
  only the wormholes show: no message, card, alert or sound comes of it.
- **The player's own finds are wormholes too**, from the source "Scans and
  Jumps": one they jumped through (`intel::jumps`), and one in a d-scan or
  the Probe Scanner's results that a character copied in the game. Nothing
  opens or sounds for them. One is gone when a later copy of the results
  hasn't got it, if that surely isn't by a filter or a part of the list:
  `intel::finds` says how that's told. In doubt it stays.
- **The picked system's card has a line for it**: the mark, "Wormhole" and
  "6h 00m ago", with the Probe Scanner's ID until the next downtime if the
  player has it: "Wormhole ABC-123". With several IDs the name is cut short,
  never the age. For an hour after somebody said that it's closed, that's
  "Wormhole closed 5m ago" in `text-secondary`, the mark struck through.
  With a wormhole and nobody reported, the card says "No recent hostiles".

**A flag by a system's name** says that it's contested, whatever Map Filter is, unless
the map shows the timers themselves: 14 px after the security status, then the time until the
start or the defender's score. It's filled while the fight runs and an outline before, so
its colour isn't the only sign, and quieter while the start is more than an hour away. "Sovereignty Timers"
under Show turns off the flags and the list, and a `?` after it says so.

**What's the player's, by a system's name.** After the security status, a tower
and a wormhole if there's one, icons of 14 px in `text`, in this order: a house for a home
station, two figures for a jump clone, `boxes` for assets (off at first: they
may be in hundreds of systems). Their characters there are on the line below: one has its portrait, round, 18 px,
and its name in `primary`; of several there are only portraits, in
the order of the Characters page, four at most, then "+2". Without a portrait it's a plain pilot. They
have a tooltip with what it is, where and whose, and the picked card has a
line for each kind with the same icon.

A name never has less room for them: names are placed first, and each has its
icons only if nothing is where they'd go; if not, they're beside the system.
The system pointed at shows them in any case. The options have a line for
them, Show, a checkbox each: Home Station, Characters' Portraits, Jump
Clones, Assets, and the legend has the same order. Ansiblex Routes and then
Sovereignty Timers come after them, and last what's only there in Nearby's rows.
Ansiblex Routes is disabled without a login that allows it. If a login doesn't allow one of those that are on, a
warning at the end says whose, with the way to Characters. If no login finds
Ansiblexes, it's silent about them: the disabled option says why itself.
The icon for assets is the only one of them that a press does something with,
so it alone has the `hover` and `pressed` fills.

**What's checked is there at every zoom**, on all of New Eden too: from afar,
where there are no names, beside a ring on the system. Watchers' towers stay on a region's map
and not on New Eden.

- **The ring** is 1.5 px in `text-strong`, with 1 px of the background on both
  sides, around each system with a home station, a jump clone or assets, at
  every zoom. It's always the outer one: outside the characters' ring in
  `primary` and the one of what's reported, inside the corners of what's
  picked, and what's pointed at has its thin grey ring around it. With ships
  around the system there's no room for it, and it's left out.
- The icons are right by the ring, with no box: the background goes 1.25 px
  around them, so they read on a gate. They go where they cover the least: never
  a name or a ring if there's any other place, then systems, then gates. Only
  when that's more than 7 px away a 1 px line in `text-secondary` leads to the
  system. Together they're called a plate here.
- It has icons of 12 px: a house, a pilot in `primary`, two figures and
  boxes, the others in `text-strong`, each with how many there are if it's more than
  one, in `count` size. Boxes have no number: that there are any is all they
  say. A region's map has portraits of 18 px in place of the pilot, four at
  most, then "+2".
- Systems less than 40 px apart share a plate on New Eden, and on a region's
  map once its systems are less than 16 px apart. The one in the middle has the
  ring, the others a dot in `text-strong`.
- **Nothing covers the ring of what's reported**, neither a plate nor its line:
  where there's no other room, the ring is drawn over them.
- The names of regions that have a plate are placed first, then the plates,
  as near as there's room, then the other names. Plates with assets alone are
  last, as there are many: the rest stays where it is when they're checked.
- Pointing at a plate says whose it is and where, by system. One of a single
  system is as good as the system: a press picks it and a right click opens
  its menu, but the card of its intel only opens from the system itself, as
  that takes the plate's place. One of several has a line for each system, ten
  at most, and says to zoom in; a press on it does nothing. The name of a
  system pointed at keeps off its plate.

**What something on the map is about is marked by corners**, as the
client marks what's selected: those of a square around the system, off
its rings and its ships, and a line from there to its card, 14 px long. The
side it leaves from is drawn whole, or it would look like a gate. So nobody
has to guess which of the systems with intel it is. The system picked has
them 2 px wide in `text-strong`, one whose card opened by itself 1 px in
`text`, fading along with it. Each has an edge of the background, to be told
from gates. Rings stay what they are: intel, the player's characters, and the thin one
of a system pointed at that has no card.

**What the pointer is on**: a plate comes first, then a system's dot, then a
name, then a dot nearby, and what lights up is what a press picks. The end of a gate
to another region opens it, as its name does. On New Eden the names of
regions come before the dots, as they are over many.

**Names keep off other systems' dots**, whatever the colours are: one goes
to another side of its system, or level with it. When every side has a
dot, it goes where it covers the fewest, and those are over its plate.

**New Eden as its regions** is a tab of its own, Regions, between New Eden and
Nearby: each region is a plate with its name, near where it is on the game's
map, and a line goes to each region its gates lead to. They're all in view:
the wheel and dragging do nothing, and Fit to Window is disabled. The regions
without gates that nobody can go to are left out; Pochven is there, without
lines.

- **On a plate** below its name, only what's there, each with the sign it has
  elsewhere on the map, and how many there are if it's more than one: the ring
  of intel for systems with hostiles, in the colour of the last report's age,
  wormholes, then what Show has checked, in its order: home stations,
  portraits, jump clones and assets, which have no number. No number is
  without a sign. The plate's edge is that of intel's ring, 2 px while it's
  new.
- **They take a second line** when one is too narrow, and a plate keeps room
  for both. There are three portraits at most, then "+2", and fewer, down to
  a pilot with a count, before anything else has no room.
- **Colours** are a bar at the bottom of the plate, 2.5 px high: how much of the
  region has each colour of the legend, in its order, the rest dim. A line
  has the colour most systems have at each end.
- **Pointing at one** lights it and its lines, in `primary`. The regions they
  go to stay as they are, the others are at 38%. A tooltip lists what's there, a line each
  with its sign: "2 systems with hostiles", "3 jump clones: Ana Prime, Ben
  Sample, +1"; hostiles with how long ago the last were reported, characters
  with how many. One with nothing there has none. A click opens the region.
  On a lit plate the counts are in `text`, and those of old intel always are.
- **The arrow keys** choose the next region that way, at first the one chosen
  last or the main's, and Enter opens it. It's lit, with the focus ring outside
  its plate in place of the map's, while the map has the keyboard, and again
  on the way back. Escape lets go of it. For a screen reader each plate is a button that says
  what's on it.
- **Names and plates grow with the window**, from 0.75 to 1.8 times. They
  never overlap, and keep off the buttons. If they don't all
  fit they get a little smaller, then the legend goes, and in a very narrow
  window they shrink to 0.63. Where they go is
  worked out off the UI thread and kept by the window's size: while it's
  resized they move along, and glide to their places 120 ms after, in 200 ms;
  at once when the desktop asks for less motion. In a tiny window a region
  that still has no room isn't drawn, nor are its lines.
- **They stay where they are**: in a window of one size a region is always in
  the same place, whatever Map Filter, the legend, intel and the characters
  are. The legend has a strip of 200 px at the left for itself, also when
  it's off; labels too long for it are cut off. Regions with a gate
  between them are on the sides of each other that the game's map has
  them.
- **The way there says where one goes**: into a region 550 ms, and the same
  way back. At once when the desktop asks for less motion, and to the other
  tabs.

**Nearby has two views**, ours as well: two icon buttons after the number of
jumps, the one shown pressed, "As in the Game" and "A Row per Jump". The
choice is kept, and each view has its own number of jumps: 5 of 10 at most as
in the game, 3 of 5 at most in rows.

- **A row per jump**: the system Nearby is about is in row 0, those a jump
  away in row 1, and so on, by gates: an Ansiblex never makes a row shorter.
  Each row's number is at both its ends, 20 px in `text-secondary`, and a 1 px
  line is between two rows.
- **It opens fitted** to what the list leaves, and that's the furthest out it
  goes. The wheel, + and -, dragging, the arrow keys and Fit to Window are as on
  the other maps, but the rows never leave the window's edges. Zoomed in, the
  lines, the numbers and "+4" go up and down with their rows, and the numbers
  stay at both sides of the window, on a ground, whichever way it's moved, and
  beside the list and the legend only where those are. The way to hostiles stays
  lit when they're out of sight. No more systems come in than those that fit.
  The zoom stays after a jump, with another character or system, and when the
  window or the list changes; another number of jumps, or the other view, starts
  fitted.
- **The legend** has a strip of its own at the left, and isn't shown if that
  leaves too little for the rows. Systems are 52 to 126 px apart. Under 84 px
  every other one is 26 px lower. Where there's no room for names beside systems
  they go under them.
- **A row that's too wide** is cut at its right end, where "+4" says how many
  are left out; its tooltip has a name per line, and says which have
  hostiles. A system with intel, with a character or that's picked is never
  left out, nor is what's on the way there: another one goes instead. If even
  those have no room, "+4" has the ring of the newest intel in it.
- **The way is lit** to each system with a card open, also if there's only
  room for its name: 3 px in `act-on`, the same orange however old the intel
  is. To a system without hostiles it's `text-strong`, once it's picked, or
  pointed at if that opens a card. Two ways of the same length are both lit.
  Names on the way are `text-strong` and always there. Meanwhile the other
  gates have 60% of their strength: with that and their 1.5 px, an orange gate
  of 0.4 space isn't taken for a way. Rings and cards keep the colours of the intel's age.
- **Cards go under their system** if they can, as the way comes from above, and
  keep off the other ways.
- **A gate along a row** bends over the systems between its ends. "Gates Within
  a Row", at the end of Show in the map's options and only there in this view,
  leaves out all gates between two systems of the same row; nothing else moves.
- **After a jump, systems slide** to their new rows in 300 ms, fast then slowing
  down, and their cards with them; those that come or go fade. Another jump
  meanwhile goes on from where they are. Those behind the same gate keep
  their order from left to right. At once when the desktop asks for less
  motion, and when the window or the list changes the room there is.

**Focus Current Location** and **Fit to Window** are at the bottom
right, as in the client: bare icons, 20 px in `text-secondary`, with
`hover` behind them and `text-strong` when pointed at. They're ours: a
dot in a ring with four ticks, and four corners. They stand left of the
list when it comes down to them, and the cards and names keep off them; the legend leaves them room.
They show things in what the list and the legend leave free. Enter and Space
do the same while the map itself has the keyboard; a button or a checkbox
that has it takes them. The first shows the character chosen beside Follow,
whether that's ticked or not: on the open map if they're on it, else on their
region's. It changes nothing else. Its tooltip says whom: "Focus Current
Location: Ana Prime (Enter)". With their location not known, it's disabled and
its tooltip says why.

**Follow**, in the row over the map after Map Filter, is a checkbox and
beside it whom: under General Main and Active Character (the
character of the EVE client that had the focus last), then under
Characters each one in the game, a chosen one who left in their place, as
"Name (not in the game)". Main is the first character in the game while the
main isn't. The choice can be used while the box is unticked, as
it's also whom Focus Current Location shows. F ticks and unticks the box. Where
Dopamisk can't tell which client has the focus, a problem icon after the choice
says so. Active Character is the main then, and also until a client has had the
focus. Dopamisk's own windows don't count: a click on the map changes nothing.
Followed, a character is the map's "you are here": Nearby and the jump range are
about them, and the fields' placeholders say their name.

**Follow or Around, one of them**: Nearby is about whoever is followed, or about
the system in Around. A system typed there, or a card's Nearby, unticks Follow.
Unticking it, or going to another region than theirs, puts the system they're in
into Around, and Nearby stays there; clearing Around ticks Follow again, and
ticked on Nearby it stays on Nearby. When nobody knows where they are, or it's on
no map, Nearby shows New Eden and a note says why. Jump Range's From has nothing
to do with it: it may be a system of its own while following.

**The character followed stays in view** on a region's map and New Eden;
Nearby is about them already, and only its rows move, once they're zoomed in:
their system is always at the same place there, so they glide only if it's out
of sight. When their system is within 15% of an edge
(at least 90 × 50 px) of what the list leaves, or out of it, the map
brings it to where Focus Current Location would, at the same zoom: a
glide of 300 ms, fast then slowing down; at once on a chart that wasn't
drawn the frame before, and when the desktop asks for less motion. One
well inside moves nothing. It waits while the map is held, while the
pointer or the keyboard is on a card, while the pointer is on a system with
sites to mine or on a site's icon, while a site is open in the card, while a
system's menu is open, its submenus included, and for 4 s after any of these, or after the player
moved or zoomed the map or picked a system from elsewhere: then it goes.

The card for new intel, which opens by itself or when its system is pointed
at, ours as well:

- **Light**: `surface-popup`, a 1 px border, 24 px rows. Two lines say
  which system, who holds it, how many are there, the worst tag and how
  far it is; then the worst pilots, and the ships. What's left out is
  counted ("+12 more") and is in the card of the system picked. An age is
  written once for the rows that share it. A ship's row has its picture
  where a pilot's portrait is, then its flag, its class's symbol and its
  name. A pilot's ship is on their row (see Messages, above), and the card is
  wider then, 440 px, for most names to fit: a longer one is cut off before
  the pilot's, and it's in the row's tooltip and what a screen reader says.
- **Tags are zKillboard's**, in its colours: see Pilots' Tags. Two to a
  pilot at most. The system's own says how many have it, "2 × Cyno", also
  when it's one: a pilot's never does. It's of hostiles only.
- **Danger is a number**, red from 50% and green below, but plain beside
  a tag of what can bring a fleet: a cyno is never shown as harmless.
  Unknown is a grey `?`.
  The tooltip has the words, Dangerous or Snuggly, and the figures.
- **Its size is known at once.** Pictures, tags and tickers have their
  place before they come, with an icon until then, and the rows stay put
  while the pointer is on them.
- **It hides nothing that matters.** Never its own system, nor another
  card; one that opens by itself also keeps off the player's characters, other new
  intel, the corners around another's system and the legend, and stays a
  label when there's no room. It's narrower when no pilot is named, and
  wider when a pilot's ship is on their row.
- **It goes by itself and can be sent away.** One that opened by itself
  fades over its last ten seconds, a step each second, with no countdown:
  pointing at it keeps it. How long it stays after the last report is the
  player's choice, at the end of the options, a minute unless they
  choose; it's disabled while these cards are off. A kill known late is in
  Intel if its card still opens. What's new elsewhere, for a minute,
  doesn't change with it. The × at its top right is as big as a row, 24 px;
  Escape, wherever the focus is, closes all that opened by themselves, then
  the card of the system picked, then the list below, then the one
  of sovereignty timers. One that was closed
  opens by itself again only for newer intel, and none takes its place. Two
  at most open by themselves.
- **The system picked has a fuller card instead**: see below.
- **A small bell marks what an alert asks for**, 14 px in `text-strong`
  after the count and the tag, with the alert's sentence in its tooltip: on
  both cards and in the list below. It's there as well when the alert was
  pausing and said nothing. The map shows all intel; alerts decide what
  interrupts.
- **Each row has the icon of who said it last**, 14 px after its age, with
  the name in its tooltip: once, for rows that one source said at the same
  time. An alert's card has that of what set it off, before the count.
- **Which open by themselves** goes by how near the list below goes: there's
  one choice for both, and it's made there. It doesn't go by the sources
  chosen there. Beside the option that switches
  these cards on is a link, "Which Intel", that opens the list and puts the
  keyboard on the choice; what's chosen is in its tooltip. There are 16 px
  before the next option. One that opens because an alert asked for it fades
  by when that was. If none can open, a warning sign in `negative` follows,
  with why in its tooltip, and a link to Alerts. The map alone (`dopamisk
  map` without Dopamisk) has no alerts: the option says that, and there's no
  New Alert.
- **After a start** the map is as if Dopamisk had been running: the last hour
  is taken in again as it happened, and a card is open for the time it would
  have left. Nothing shows that it was started, and nothing old alerts or
  makes a sound.
- **New Alert**, with a bell, in a system's menu, starts an alert for that
  system in Alerts, and is Edit Alert if one asked for it. Nothing is saved until the player does, and an alert being
  edited isn't lost.
- On a row pointed at, dim and coloured text turns to `text`: the
  coloured ones don't have enough contrast on `hover`.

The card of the system picked, one at a time:

- **At its top** is the holder's logo, 64 px, and beside it the system's name,
  which leads to its kills on zKillboard, then who holds it, then the region,
  which opens it, and the distance in light-years. `⋮` has the system's menu,
  with Nearby first and Open Holder on Dotlan among the pages: nothing else
  on the card has room for them. In the card for new intel the holder is at the
  right of the title and leads to Dotlan itself, for the pointer only.
- **The line with the count** says how many are there, how long ago the last
  report was and the jumps away. Pressed, it opens the system's messages in
  Intel, and an icon at its end says so. Its bell is a button of its own.
  Without intel it says "No recent intel" in `text-secondary`.
- **Distances start at one character**, the jumps and the light-years alike:
  the one chosen beside Follow, or the nearest if that one isn't in the game.
  The tooltip says whom: "7 jumps from Ana Prime in HED-GP".
- **Then its parts**, a line between them, each only if there is one: the
  Sovereignty Hub's timer, the intel in the rows of the card for new intel, the
  sites to mine, the counts of the last hour and what the player has there.
  Twelve rows of intel show, and the others scroll.
- **What it shows is a way to choose Map Filter**: the holder, the hub, the
  light-years and each count show that on the map, and the same again goes
  back to the filter before. The one the map shows has a frame in
  `text-strong` and a funnel, the counts only the frame. The card stays where
  it is meanwhile, under the pointer.
- **Then what was there before**, only in this card: what a newer report
  replaced, or was said to be clear, under a line "Earlier" in
  `text-secondary` with when it went at the right ("replaced 4m ago",
  "reported clear 4m ago"), its rows in `text-secondary` as what's gone in
  Intel, each with its own age. A pilot named there makes the card as wide
  as one with pilots now, and a pilot's ship there as one with a ship now. They scroll with the rows of now, which always
  come first, and nothing counts them: not the card's count, its popup,
  the map or the alerts. They go when they would have, a dozen at most a
  system.
- **It stays**: it doesn't fade, and goes along when the map is dragged
  or zoomed, on the same side as long as it can. ×, Escape, or a click
  elsewhere on the map closes it. Out of sight with its system, it's
  back with it, and Escape closes the list before it.
- **It's beside its system**, on the side with room, over neither the
  system, the list nor the two buttons; also off the other cards, the
  legend, the player's characters and other intel if it can. Picked with its card
  for new intel open, it starts where that was, its first lines on that
  card's and its rows going on below, so nothing it said moves: over the
  legend if need be, which then hides, but off the other cards. If there's
  no room the map moves, no further than it takes to show both. That's
  when a system is picked, the list opens or the window changes size:
  never while the player moves the map or goes back to a place, when it
  shows fewer rows instead, three at least. In a window too small for all
  that it's in the corner furthest from its system.
- **Tab reaches** its title, ×, rows and buttons. Nothing in it moves
  while the pointer or the keyboard is on it; how many, and how long
  ago, is always as it is now.

**Intel** (see below) is listed by system over the map, by a button of its
own on it, "Show Intel List", at the top right to begin with. The map
itself shows all intel, whatever is chosen there.

- **The button can go anywhere on the map**, as the dock's icons do: a
  press that moves 4 px is a drag, and the button follows the pointer on
  `primary-hover`, over everything, while nothing else on
  the map moves. Letting go leaves it there; the right button or Escape
  puts it back. It keeps 8 px inside the map, and off the legend and the
  two buttons at the bottom right: dropped on them, it goes to the nearest
  place beside them. It's kept by the corner nearest to it, so that it stays
  in that corner when the window changes size, per window and across
  restarts. Its tooltip adds "Drag to move it, right click for more".
- **Its menu**, by a right click, the Menu key or `Shift+F10`: Top Left,
  Top Right, Bottom Left, Bottom Right, which send it there and close the
  menu, and Reset Position, off where it was at first. It's lit while the
  menu is open. That's how the keyboard moves it. Tab reaches it right
  after the map itself, which follows the options button, and before the
  list, the cards and the buttons at the bottom right, wherever it is. It
  has `selected` while the list is open, and names keep off it.
- **It's the Intel window's own list of systems**, with the same choices:
  a change in either is one in both, and the Sources list says so ("Also
  for the Intel window."). Its header says "Systems", with "Open Intel",
  a link to the window's messages, its own `⋮` for the order (Newest
  First, Nearest First), and `×`. It is laid out as in a narrow window, the
  search on a line of its own. Its rows look as the Intel window's `⋮` sets
  them: Compact, Pictures, Region and Source Names count for both.
- **Where things go**: the list opens by the button, 320 px wide and as
  high as its rows: below it in the map's top half, above it in the bottom
  half, lined up with its right side in the right half, its left side in
  the left half. It keeps 8 px inside the map, and above the legend on the
  legend's side. The cards and the legend keep to what's left: in a window
  of 720 px that's 384 px, enough for a card: one with a pilot's ship,
  440 px elsewhere, is no wider than that then. The map stays as it is when
  the list opens, unless a system picked and its card need room; names keep
  off the list. The two buttons at the bottom right go left of it only when
  it comes down to them.
- **Pressing a system's row** picks it: its card opens beside it, and
  the map moves there if it's out of sight or there's no room. The row has
  the `selected` fill as long. One whose system isn't on the map opens in
  place.
- **What's typed in its search** does nothing to the map, whose keys are
  letters too.

**Sovereignty Timers** are a list over the map, as intel's is, with the Sovereignty
filter alone:

- **Its button** is a flag at the top left, "Show Sovereignty Timers" and "Hide
  Sovereignty Timers", with how many there are in New Eden. It switches the map too: from
  who holds what to the timers, and back. Unlike intel's it stays where it is.
- **The list** has those that run under "Running", then the others under "Next". A row
  has the circle the map has, the system with its region, the defender below, and at the
  right how it stands, its time and the jumps, "–" if no gates lead there. Times are
  EVE's, which the header says once. A press picks the system, in another region too, and
  its row has the `selected` fill as long.
- **If EVE doesn't answer**, a line on top says so, and that these may not be up to date.
  "No sovereignty timers now" is only said when EVE answered that.
- **What EVE doesn't tell** isn't filled in: who attacks, who won, where the nodes are.
  A defender whose name isn't known is "Unknown".

Ships reported are small symbols around their system, their classes told
apart by shape and not by colour. Friends' are in `friend`, with a small
plus at the top right, and come after the others; the rest are white,
also those nobody knows whose they are. They're drawn by us, with the outlines EVE's
overview has, so that players know them at once: a corvette or a mining
frigate is smaller than a frigate or a barge, and the Rorqual has the
freighter's, though the legend and tooltips name it apart. Somebody whose ship
nobody named gets an outline EVE doesn't have, and a fainter one: it
mustn't pass for a frigate. The legend names the classes on the chart,
eight at most and always that one, and counts the rest. Over the ships
go the names of systems with intel, with the player's characters, pointed at or
picked, and the rings around the last two.

They turn around their system, slowly and upright, while the intel is
less than five minutes old, and then stand still where they are. This is
an exception to "No decorative motion", because it says something:
what moves may still be there. So that it stays worth it:

- It's slow, a turn in half a minute, and never blinks, speeds up or
  changes size. Eight ships to a system and eight systems turn at most,
  the nearest to the player's characters first.
- If the desktop asks for reduced motion, nothing moves.
- It takes ten steps a second, which draw the ships again and nothing
  else of the map, and none while nothing fresh is seen or the window
  isn't.

## Intel

All the intel there is: what the intel channels say, kills, what the
player's clients saw, structures that EVE says are attacked and what Dopamisk
says of itself. What else EVE notifies of is in Notifications. A
notification interrupts and goes; Intel keeps what it said. It's one view
in two places over the same intel: **Systems**, where hostiles are, over the
map (see Map), and **Messages**, what came in, word for word, in its window.
The search, how near and the sources are over both lists and count for both.
"Open Intel", in the map's list or a notification, opens the window; a
notification about one system opens it on that system's messages.

- **Its icon** is our drawing of the one EVE has for its notifications, in
  the dock, the Main Window, its window and on the map's button.
- **Every piece says where it's from**, by an icon of 14 px in
  `text-secondary` before it, and its name: a speech bubble for chat, a bar
  over a triangle for zKillboard, the shield of the In-Game Threat alert for
  Threats, an inbox for Structures Attacked, a tower with an eye for an
  intel watcher (a website that watches Local), the scanner's sign for
  Scans and Jumps (the wormholes that the player's characters found),
  Dopamisk's logo for its own.
  Threats is Local, the overview and what happens to the player's own
  characters: the words tell them apart. Under 480 px, or with Source Names
  off, the icon is alone. Its tooltip has the name in any case, who and
  when. A person is a pilot, never a source.
- **A row for each system**, never two: a dot if it's new, how long ago,
  right aligned, the system in `primary`, how far ("Here"), a bell if an
  alert asked for it, then **a line for each source** with what it said.
  What two said is on the line of who spoke last. A line older than its row
  says so ("4m ago:"). The systems' column is as wide as the widest in it: it
  grows at once, and shrinks only when the player changes what's listed or
  most of what it was fitted to is gone.
- **Clear counts for the whole system**, whoever said it, and is listed with
  what it clears.
- **Earlier** is a header above the systems that have been quiet for longer
  than intel counts, in `text-secondary`: for an hour, a day for what EVE
  notified of, as long as Dopamisk runs for what an alert asked for.
- **Wormholes** is a header above the systems with nothing going on but a
  wormhole still open, before Earlier. Anywhere in the list its line has the
  map's violet mark: "Wormhole, 3h 12m ago". In Messages the words that
  reported one have the mark before them, and those that closed one the
  mark struck through, in `text-secondary`.
- **Pressed, a row picks its system** on the map, with its card (see Map).
  One whose system isn't on the map (a wormhole) opens in place, one at a
  time: what each source said, word for word, the pilots with tags and
  danger, and Show Messages, and New Alert, or Edit Alert if one asked for
  it. Another press closes it, or Escape. The system's name goes to the map. On a row
  pointed at or picked, dim and coloured text turns to `text`, as on the
  map's cards.
- **Show Messages** opens the window on that system's messages alone, which a
  chip over the list says, with a cross ("HED-GP ×"). It's a step for Back,
  not a search.
- **What's listed**: a source that's unticked is gone, also what an alert asked
  for of it, and what's new doesn't count it: one rule is easier to trust, and
  the notification came all the same. How near never leaves out what an
  alert asked for; with "Only Alerts" an alert has to have asked. All that
  EVE says of the player's own is in Notifications, however far. A message that names no system
  is always there: how near it is can't be known.
- **A number, or a dot.** On the icon's corner, 16 px high, in the map's
  dark colour on `primary`: how much of what alerts asked for is new, also
  if the alert was pausing, and threats. Other news only has a dot, 6 px in
  `primary`: a number that's always there says nothing. Neither moves anything
  as it comes and goes, and tooltip and screen reader say it: "Intel, 3 from
  your alerts", "Intel, other news". It's of what the window would list, but
  for its search. "Reported clear" is never new, nor are friends alone,
  unless an alert asked for them.
- **What's new has a dot** before its age, 6 px in `primary`. It's been seen
  once the pointer moves over the list, a key is pressed in it, or its
  notification was clicked or closed: the list may be open where nobody
  looks. The dot goes when the list is opened again.
- **Who was seen in Local or on the overview** is what the player's own client
  showed when an alert went off, however that told of it: "3 hostiles in
  Local". Who they are comes into it as it's read, which is nothing new to
  count.
- **What EVE notifies of** is only here if a structure of the player's, or
  sovereignty, is in danger in a system: that's for whoever is near. It has the
  `warning` icon. If EVE can't be asked for some character, the Sources
  list says so in `text-secondary`, as nobody may miss it; only an alert that
  can't go off says it in `negative`.
- **Rows wait for the pointer to rest**, and stay where they are under it or
  when the list is scrolled.
- **zKillboard without an answer** for three minutes, or still asking to wait
  when Dopamisk starts, is told in a line in `text` over the list, and under
  "Kills from zKillboard" in Settings:
  "zKillboard isn't answering: kills are missing. Next try in 4 min." It has
  no icon and no button, as nobody can do anything about it, and goes once
  there's an answer. An empty list then only speaks of chat. A window whose
  Sources leave zKillboard out doesn't tell.
- **With nothing to list** it says why, with one button that helps: "Show All
  Sources", "Show All of New Eden", "Choose Intel Channels" or "Open Alerts". A
  search that only matches what's farther away says that.

## Notifications

All that EVE has told the characters who are logged in, as far back as EVE
still has it, in a window of its own: a list to look things up in. Intel is
for what's near and now, and only has the attacks among these.

- **Its icon** is the bell, in the dock and the tray too. In Kinds the bell
  beside a kind means its alert: it's small, at the end of the row, under
  "Alert". What came from EVE is the inbox where nothing says more of it. The
  number on its corner is how many are new, of those the
  window's filters let in: all of them, as there's nothing else in it.
- **Bands** of 24 px part the days, by EVE time: Today, Yesterday, then the
  date. Over them, **Under Attack** has what goes on, one row for each
  structure: until the time EVE gave is over, or for an hour after the last
  it told of if it gave none. What else EVE told of the same attack is in its
  row, which a press opens, also if similar ones aren't grouped.
- **What happened** is in the game's own words, shortened to fit a row:
  "Standings decreased", "Under attack", "Ownership transferred".
- **A row** is 48 px: a dot if it's new, the picture of what it's about
  (32 px: the structure, a logo or a portrait, or the inbox), what happened
  in `text-strong`, to what, and the system in `primary`, which leads to the
  map; the picture is of whoever sent it if it's about no thing, such as the
  logo of a faction or an NPC corporation that changed a standing; below it its name, by whom and the rest in `text-secondary`. At the
  right how long until what's next ("**1d 4h** until attackable"), whom it was
  told, as portraits of 20 px, and when. One told to several characters is
  one row.
- **Contracts** are rows like the others: "Contract accepted Drake in Jita".
  One that holds several things is called by the first, a ship if there's one,
  with the rest in its tooltip: "Sabre and 11 more". Below are the other one's
  name and the ISK. A courier says where it goes, and "**2d 22h** to complete".
  A failed one has what happened in `negative`. A press opens its page
  in Contracts.
- **Mail** has its subject for what happened, and below it who it's from and, if
  it isn't only to the character, to whom. A press opens it under its row, one
  at a time, as long as it is, so that there's one thing to scroll. No mail
  stands for another. What the character sent isn't listed.
- **What a mail says** is in `text`, with bold in `text-strong`: colours, sizes
  and pictures of its own are left out. Links are in `primary` and underlined,
  and only pilots, corporations, alliances, systems and websites are any, with
  at most 300 letters. After
  a website's comes its name in brackets, unless the link says it: a stranger
  wrote it. Its tooltip is the whole address. The text is one tab stop, whose
  menu has Copy Text and the links, a website by its address.
- **What's in danger** has the alert icon and what happened in `negative`. What
  goes on also has a 2 px edge and a ground that's a bit red, and only `text`
  and `text-strong` beside the red.
- **Names lead to more on them**: a pilot's to EVE Who, a corporation's or an
  alliance's to Dotlan, a system's to the map, as their tooltips say. They're
  in `primary` beside what happened; below it, and in what's opened, they look
  like the text around them, so that a row isn't full of colour, and are
  underlined, in `text-strong`, under the pointer. A right click opens their
  menu: Copy Name, then the websites, or what a system has on the map. Those
  without a page (factions, agents) are plain text; only a system's card on the
  map leads from a faction to its corporations on Dotlan. The names of a row
  are one tab stop, with the ring around the words: Enter opens their menu, or
  one that has each of them if there are several. The row whose menu is open
  keeps `hover`.
- **What says the same is one row**, from three on: how many there are is
  after the name, with the caret ("17 times"), in `text-secondary`; since when,
  and how much each or in all, are below. A press opens it, the last three
  first, on `surface-sunken`. Structures handed to one corporation within an
  hour of each other are one row too, whichever they are and with others in
  between: "Ownership transferred to Example Corp", with "5 structures" and
  the picture of their type if it's the same. Opened, each has its name and
  system. "Group Similar Notifications" in the window menu turns it off.
- **Under 680 px** the time that's left has no words, so that what happened
  isn't cut: its tooltip says them. **Under 520 px** the filters are under the
  search. **Under 480 px** one portrait stands for those told, and the type of
  a structure is left to its picture. A row that stands for several has only
  their number beside what happened: whom it's about is below.
- **The row pointed at**, if it opens, and the one whose menu is open have all
  their words in `text` or `text-strong`: colours can't be read on `hover`. The
  dot and the red edge keep theirs.
  "Show 14 More" leaves the keyboard on the first row it showed.
- **Kinds** lists the groups, each with what's in it under a caret, and
  **Characters** those who are logged in. What's left out isn't counted as new.
  An alert comes all the same. The bell beside a kind leads to its alert.
- **A text that Dopamisk can't read** shows its title alone: never a number that
  may be wrong.
- **What's been seen** is kept as one time for each character's ID, nothing
  else, apart for notifications, contracts and mail. A mail that was read in
  the game isn't new. The first time, all that's there counts as seen.
- **With nothing to list** it says so in the middle: that EVE is being asked,
  didn't answer or has nothing yet, that the keyring is locked, with "Unlock
  Keyring", or that nobody is logged in, with "Log In with EVE". If EVE stops
  answering later, a line over the list says so.

## Opportunities

The projects of the player's corporations, in a window that looks and
moves like the game's Opportunities: who knows that one knows this one.

- **Its tabs are in the title bar**, in the place of the title:
  "Opportunities", and "Active" for what the player's characters
  contributed to and still can. The window's own title, which other
  programs and a shared screen can see, is always "Opportunities": never
  a project's or a corporation's name.
- **Its icon**, a dot in a ring of four uneven pieces, is drawn by us after
  the game's. It's one colour, as all are, and its gaps stay open at the
  smallest size, 20 px in the title bar.
- **The rail** at the left has the shelves as icons: all, corporation
  projects and the four career paths. Pointed at, or with the keyboard on it, it opens
  over the page, 58 to 240 px, with their names, how many each has, and the
  other tags. The page under it doesn't move. The gear opens Characters.
- **A line under the title bar** has « and », and says where one is. Back
  returns to the card one came from, with the list scrolled as it was and as
  much of it shown.
- **A section for each corporation**, under its logo and name. With one
  corporation, that's over the search and the filters instead.
- **A card** is 176 px high and at least 300 px wide, with its bottom right corner cut. It
  says what's to be done and for which path, the nearest place and how
  far that is from the characters in that corporation, the project's
  name on two lines at most, the ISK that are left, and who of the
  player's contributed. The ring says how far it is. Its colours are the theme's
  `primary`, and `positive` once it's completed.
- **The list** has the same on lines of 36 px. A narrow window leaves out
  the faces first, then the places and then the ISK, so that the names stay
  whole. On a project's page, the characters' numbers go under their names.
- **Nothing moves under the pointer**: while it's on the list, what comes in
  changes the cards but not their order. That waits until the pointer has left.
- **What isn't known yet** is said on one line over the list: which corporation
  EVE won't show, how many projects it hasn't told all about, or that it didn't
  answer. "Nothing Active" only shows once all the contributions are known.
- **Kept over a restart**: the tab, the sort order, cards or the list, and the
  filters for what pays, contributions, limits and distance. Never which shelf,
  corporation or project was open, nor what was searched for.
- **Many projects**: 100 at first, and "Show 100 More" under them, which puts
  the keyboard on the first new one. Only those in sight are drawn.
- **What isn't there isn't drawn**: a project that pays nothing has no ISK
  on its card, one without a place no place, and one for a whole region no Set
  Destination. What EVE has names for only in the game, such as the kinds of
  signatures, is left out too, or counted beside what has one: "Sabre and
  1 more".
- **Right click** on a card or a place opens the system's menu, as everywhere,
  and so does the Menu key. It only lists the structures that are known already:
  looking there for more would write the project's system to the disk.

What moves, measured in the game. Nothing does when the desktop asks for
reduced motion, nor when the window opens:

| What | How long |
| --- | --- |
| The rail opens and closes; the names fade in from a third of the way | 200 ms |
| A card lights up, and goes back | 100 ms, 120 ms |
| Another page: the old one goes at once, the new one fades in | 340 ms |
| The line that says where one is, letter by letter | 140 ms |
| The large ring and the characters' meters fill | 700 ms |

All go slow, fast, slow, except the letters. None holds anything back: a click counts from
the first frame.

**No project leaves the window.** They're a corporation's secrets: they're
kept in memory only, never in a log, an error, the config, a cache on disk or the
window's title, and what only one character could see goes with that
character's login. Ten minutes after the window closed, all of it is
forgotten, also if the computer slept meanwhile. In an open window, so is what
EVE last told of a corporation more than ten minutes ago.

## Contracts

The contracts of the characters who are logged in, all together, in a window
of its own. Its icon is a scroll. The window's title is always "Contracts":
never what's in one.

- **Bands** of 24 px part them: Requires Attention, Outstanding, In Progress
  and Finished, each with how many. At the right are the ISK "to get" and "to
  pay", and how many couriers are "to deliver". One without contracts isn't
  there. Finished is folded until it's pressed, but not in a search.
- **Requires Attention** isn't the game's: it has those of the player's that
  expired or were rejected, and the couriers that are late.
- **What ends soonest is first**; in Requires Attention and Finished, what
  happened last.
- **A row** is 48 px: the portrait of the player's character (32 px), what the
  issuer wrote, as people know a contract by it, then what's in it, quieter,
  and the system in `primary`, which leads to the map; below it the
  kind and with whom, in `text-secondary`. At the right the ISK, "to get" or
  "to pay" for that character, the date it was issued, and how long is left.
  Without anything written, what's in it is in `text-strong`. An auction has its
  "starting bid", which is in no sum.
- **Between two of the player's characters** it's one row with both portraits,
  and in no sum.
- **Under 680 px** the date it was issued goes. **Under 560 px** the time is
  under the ISK, and what's in it is on the second line. Both are always there.
- **Compact Mode**, in the window menu, has one line for each.
- **Types and Characters** are check lists beside the search, or under it where
  three fields don't fit, as in Notifications. The types are the game's, in its
  order: Auction, Courier, Item Exchange. One that EVE sends beyond them is
  listed while all three are ticked. The bands and their sums only have what's
  picked.
- **A press opens its page**, in the game's words:
  Availability, Buyer Will Pay, Buyer Will Get. What the issuer wrote is its
  heading, with what's in it and where below. From 880 px on, what's known is
  in two columns: what and where, then when. What isn't known has no line.
  What each side gives is a table: the item with its picture (24 px), Qty,
  Type and, only if there's a blueprint, whether it's an Original or a Copy.
  Ships are first, then those of a group together. An auction has its bids, the
  highest first, with who and when. A courier has its Reward and Collateral,
  beside each other from 880 px on, and Contents, which says that EVE doesn't
  list what's in it.
- **Whatever an issuer wrote** is a stranger's: plain text, on one line, cut
  where it doesn't fit, with all of it in the tooltip.
- **A search** finds any item in a contract, also what the issuer wants for it.
  Such a row has the items found in place of what's in it: "3 Scourge Light
  Missile and 2 more". On its page they're first in the table.
- **What's in them** is asked for the rows in sight first, then for all others,
  and slowly, so that Notifications never waits for it. Until then a row has
  its kind for a name. A search says below the list how many it can't look
  into yet: "Still reading 4 contracts".

## Responsiveness

Whatever the player does shows in the next frame. A window that draws
late feels sluggish even when nothing is slow.

- **Every input answers at once.** Hover, press, focus and typing each
  change something on screen straight away (a slider, which follows the
  pointer once pressed, doesn't react to hover). A control that acts on
  release shows `pressed` from the moment the button goes down; an icon
  with no frame, as the `×` that clears a field, steps back to `text`
  instead. In
  gpui, a hover style only repaints in time on an element with an id.
- **Act on press when there's nothing to take back**: an entry of
  the Main Window that opens one, an icon of the dock that can't be dragged. Buttons and checkboxes act on
  release, so a press can be cancelled by moving off.
- **No decorative motion.** Lists, tooltips and screens appear and go
  at once: no fade, slide or show delay, a toolkit's defaults included.
  Only a submenu waits a moment on hover, or each one the pointer passes
  would open (Context menu).
  Seven things move, and all say something: the spinner, or a button's icon, while a
  job runs, the light that passes once over a button that's done (see "A button says
  what it did"), the ships around a system with fresh intel on the map, the
  map itself when it brings the character followed back into view (see
  Map: a short glide says which way they went), the systems of Nearby's
  rows, which slide to their new rows after a jump while those that come or
  go fade (see Map), the map's regions on the way into one or back (see
  Map), and what blinks in EVE, on the Overview page: there it shows a
  setting, has a button that pauses it, and stands still when the desktop
  asks for less motion. One other thing fades, the map's cards that opened
  by themselves, to say that they're about to go. And one window moves as the game's does, because
  it's a copy of it: Opportunities, whose movements are listed there. No
  other window takes them over.
- **Nothing slow on the UI thread.** Writing files, reading more than a
  small one, scanning folders or processes, waiting for a reply from
  another process and decoding large images run in the background, and
  the result is shown when it comes. A value the player sets shows
  before it's saved.
- **Hold to repeat.** A control that steps a value (a spinner arrow)
  keeps stepping while it's held, with the mouse as with the keyboard.
- **Redraw only on a change.** A timer that polls compares first, and
  redraws when the value is another one.
- **What EVE saves shows by itself.** EVE saves an account's settings about
  once a minute while it runs. A page that follows them, as Overview does,
  looks at the files' times once a second while it's seen, and reads only
  those that changed. Nothing moves unless what's shown is another: the
  focus, an open list and how far it's scrolled stay. What the player
  changed stays on top, and a line says what of it couldn't. A field that's
  typed in is left alone until the focus leaves it. "Updated from the game
  at 13:21." is beside "No changes." for a few seconds.
- **No flicker.** Work that's over in a moment doesn't move the layout,
  or grey controls out and back.

## Accessibility (where we go beyond EVE)

EVE barely marks keyboard focus: the search field looks the same
focused or not. Dopamisk must be usable from the keyboard, so:

- Every focusable control shows keyboard focus with a ring: the
  control's own shape (cut corners included), 1 px `border-primary`,
  3 px outside it, drawn over the layout so nothing moves. Rows (a
  checkbox, a radio button, a nav item) get a rectangle round the box
  and the label. Rows that touch, as in a list of characters, have it
  along their own edge. Text inputs and dropdowns show focus by their
  border instead, since typing goes there. No ring while the window isn't
  focused, and none after a mouse click.
- When pressing a control makes it go, as the arrow back after a volume,
  the focus moves to the next one in its row.
- Text meant to be read keeps a contrast of at least 4.5 against its
  surface. `text-disabled` and decorative caps labels are exempt, and a
  card of the map in its last ten seconds: pointing at it brings it back.
  Thin borders don't count as text.
- Meaning is never carried by colour alone: errors also say what's
  wrong, and statuses have words ("clear", "3 entries").

## Dopamisk today vs these guidelines

From the screenshots `150549`–`150609`:

| Today | Guideline |
|---|---|
| A big "Dopamisk" banner across the top | A 40–48 px window header with icon and title |
| JetBrains Mono everywhere | EVE Sans Neue, monospace only for paths and keys |
| Buttons filled with the accent, dark text | Outlined, faint tint, light text, cut corner |
| Section headers bold, in the accent, underlined | Regular, `text-strong`, in a faint bar |
| Selected sidebar item filled with the accent, dark text | No sidebar: tabs in the header, underlined |
| Checkboxes filled with the accent | Black square, accent check mark |
| Radio buttons with an accent ring | Black circle, grey ring, accent dot |
| Sliders: thick track filled with the accent, round knob | Thin dark track, no fill, small accent tick |
| Sentence case labels and buttons ("Restack EVE Windows" aside) | Title Case |
| Rounded inputs and dropdowns on a light grey fill | Sunken fill, square, cut corner |
| Background `#2e3440` (Nord grey, blue-ish and light) | `#232425`, darker and neutral |
| Paragraphs of help under each section | One dim line, the rest in a `?` tooltip |
| Footer links in the accent | Action bar, right aligned, buttons |
| Already right: label column on the left, red for blocking conditions, green for "clear", the Nord accent | Keep |

Text size today is already about right (same cap height as EVE's body
text).

## How this is checked

- **Mechanical, in `scripts/check.sh` and unit tests:**
  - `src/panel/literals.rs` fails on a colour literal (`rgb(`, `0x`
    or `#` hex) or a `px(<number>)` anywhere under `src/panel/` except
    `tokens.rs` and `theme.rs`: colours and sizes come only from there.
  - `src/panel/tokens.rs` checks the contrast of each text token on
    each surface it's used on, in every preset and Nord, focused and
    unfocused.
  - `src/panel/wording.rs` fails on a button, link, checkbox, choice or
    menu item that isn't in Title Case, that says Your, or that has another word
    for an action named in "One action, one name". It only sees labels
    written where the control is made.
- **Judgement, by the `ui-reviewer` agent:** given a diff and a
  screenshot of the changed window, it compares against this document
  and the reference screenshots, and reports drift: density, hierarchy,
  alignment, component style, missing states, wording. It also searches
  the rest of the panel for what does the same as a new or renamed
  control, which a diff doesn't show. It doesn't edit.

## Decided

- The features are in a Main Window and the settings in a window of their
  own, with tabs in its header instead of a sidebar, and two columns where
  they fit (2026-12-23). The label column is 160 for it, not 200.
- The titles of sections are in a bar tinted with the accent, which EVE
  doesn't have: with two columns, the eye needs the sections' edges
  (2026-12-23).
- Title Case for labels, as EVE does (2026-12-17).
- Dopamisk follows the main character's EVE colour theme, one theme for
  the whole UI (2026-12-17). That's the default: another character's
  can be used, or a theme chosen for Dopamisk alone, one of EVE's presets or
  custom ones (2026-12-26).
- EVE's own themes are changed in the game, not here (2026-12-26).
- Dopamisk follows "Only tint active window's background"; it ignores
  "Match theme to active ship" (2026-12-17).
- Compact mode is for the windows with lists of messages, Intel and
  Notifications, from the window menu (2026-12-21).
  Before that there was to be none (2026-12-17).
- Menu items are at detail size: their capitals are 10 px, as in the client
  (2026-12-21).
- From the first review of the gpui panel (2026-12-17): `text-muted`
  merged into `text-secondary`; `negative` at `#ff5056`; sidebar and
  label column at 200, with a stacked form row; no text shadow;
  `primary-hover`; `secondary` and `warning` aren't text colours; hover
  states for every control; only outer corners cut in a row of buttons;
  client-side decorations; one focus ring geometry, hidden in an
  inactive window; group headers in `text-secondary`; the type scale
  re-measured to 14 / 15 / 15 / 20 / 24. GPUI Kit's popups and
  scrollbars stay tinted when the window loses focus (they take the
  kit's theme, which follows the focused window's tokens).

- One Intel window in place of Intel Reports and the Feed: they split one
  subject by how each was built. One is enough: there are no more windows of
  it, each with its own filters (2026-12-22).
- zKillboard's icon is a bar over a triangle, drawn by us, and Local, the
  overview and what happens to the player's characters are Threats, with the
  shield (2026-12-22).
- The Intel Scanner's icon is waves over a dot, like the one EVE has for its
  Directional Scanner, and the one for a dscan.info link is a radar that's open
  at a corner. Both are drawn by us (2026-12-27).
- A heading in a menu is `text-secondary` mixed with a little of `text`: by
  itself it's 4.48 on `surface-menu` in Nord, just under 4.5 (2026-12-24).

## Open questions

1. The name of the 4th theme key.
2. The IDs of Amarr, Caldari, Carbon, Gallente, Minmatar and ORE. After
   the eight switches EVE saved the file once, so only the last ID
   (SOE) was kept: switch to one preset, wait until the file changes,
   read it, then the next.
