# Dopamisk design guidelines

Status: draft, 2026-12-17. This is how Dopamisk's windows should look
and behave. It applies to the config panel, the map and any later
window. It's written for whoever changes the UI, people and agents
alike, and it's the reference the `ui-reviewer` agent checks against.

## Goal

Dopamisk should look at home next to the EVE client: it should read
like one more Photon window, not like a generic desktop app. It should
not be a copy of CCP's UI:

- No CCP logos, icons, art or screenshots in the repository or the
  binary. EVE Sans Neue is loaded at run time from the EVE shared
  cache, never bundled (the region map's font loader does this).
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
   focus. Green, red and the warning colour carry meaning, never
   decoration.
3. **Outlined, not filled.** Buttons and fields are thin outlines over
   a faint tint. A filled accent block is rare and reserved for the
   primary action of a dialog.
4. **One line of help, not a paragraph.** A section gets a short dim
   subtitle. Longer explanations go in a tooltip or a `?` icon.
5. **Theme-driven.** Every colour derives from four theme colours, as
   in EVE's colour themes, so a theme change recolours everything.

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

Not covered yet: a focused button, progress bars, notifications.
EVE has no toggle switches: use checkboxes.

## Theme

EVE themes have four colours. We use the same model, under our own
names:

| Seed | EVE key | Use |
|---|---|---|
| `primary` | `accent` | selection, checks, sliders, primary action, focus outline |
| `secondary` | `focus` | second accent (card headers, links) |
| `background` | `tint` | window background tint |
| `warning` | 4th key (an interned marshal string, not decoded yet) | warning, alert, destructive |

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

### Following the EVE theme

Dopamisk uses one theme for its whole UI: the main character's. It
reads it from the EVE settings files, which Dopamisk already parses
(`src/eve_settings/marshal.rs`), and recolours itself when they change.
Found on 2026-12-17 by switching Ryncke from Nord to Photon and diffing
against a backup:

- **Which theme:** `core_char_<character id>.dat`, group `ui`, key
  `wndColorThemeID`. A preset is a path, and not always its display
  name: Photon is `UI/ColorThemes/Photon` but Servant Sisters of EVE is
  `UI/ColorThemes/SOE`. The other six IDs aren't confirmed yet. A custom
  theme is a UUID, e.g.
  `a5bc3bf9-15ce-49e6-bc02-2eab1ff44e4a` for Nord.
- **Custom theme colours:** `core_user_<account id>.dat`, key
  `custom_color_themes` = `{version: 1, themes: {<uuid>: {name, tint,
  accent, focus, <4th>}}}`. Colours are `#AARRGGBB` strings
  (`#ff88c0d0`).
- **Presets:** their colours aren't in the settings files, so Dopamisk
  ships the table above.
- **Fallback:** Photon, when the main isn't set, the file can't be read,
  or the ID is unknown.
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

Dopamisk follows the main character's value. Each Dopamisk window
(panel, map) picks `surface` from the tinted or the neutral set
depending on that setting and on whether it has focus. The previews
and the client list are excluded: they mirror EVE clients and keep
their own look.

### Deriving the surfaces

Measured across the eight presets (`152726`–`152841`) and Nord:

- **Checks, radio dots and slider handles are `primary` exactly**, in
  every theme.
- **Window backgrounds are dark in every theme**, close to the `tint`.
  EVE windows are translucent (transparency at Full, blur on), so the
  game scene behind them shifts the measured values by a few steps.
  Dopamisk windows are opaque, so we fix a formula that lands where
  EVE does:
  - `surface` = `background` + white 3% (Nord `#1f2126` → `#252629`,
    measured `#232425`; Photon `#060a0c` → `#0d1113`).
  - `surface-raised` (sidebar) = `background` + white 5%.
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
token lives in one theme module. No colour literal anywhere else.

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
| `text-secondary` | `#919292` | 5.0 | subtitles, help, column headers, placeholder (`#8d8a8a`) |
| `text-muted` | `#858585` | 4.3 | unselected tabs, the "PRESETS" kind of caps label (`#6a6668`, decorative only) |
| `text-disabled` | `#636364` | 2.6 | disabled values (exempt from contrast rules) |
| `text-disabled-label` | `#757676` | 3.3 | label of a disabled row (exempt) |

Text has a 1 px black shadow at 50% offset (1, 1), as in Rift.

### State

| Token | Value | Derivation |
|---|---|---|
| `hover` | `#2a363b` | primary 16% over the row |
| `selected` | `#333f43` | primary 25% (EVE: 14–33% by theme; 17% in Nord): selected nav item |
| `selected-item` | `#313c41` | primary 12%: highlighted dropdown item |
| `control-fill` | `#2a3033` | primary 8%: secondary button |
| `control-fill-neutral` | `#2a2728` | white 5%: dialog secondary button |
| `primary-fill` | `#3f4e53` | primary 33%: primary button |
| `selected-bar` | `#88c0d0` | primary 100%, 1 px, left edge of the selected nav item |
| `tab-underline` | `#b0b0b0` | light grey, 1 px under the selected tab (not the accent) |

### Meaning

| Token | Value | Use |
|---|---|---|
| `positive` | `#8dc169` | gains, "clear", success |
| `negative` | `#ff454b` | losses, errors, blocking conditions |
| `warning` | theme `warning` seed | caution, destructive menu items (the orange `!` on Close) |
| standing colours | from the overview rows: blue `#141b2b`, green `#0b130c` row tints | threat lists |

### Security status (map, system names)

From Rift's `SecurityColors.kt`, which matches the client:

| ≥ 1.0 | 0.9 | 0.8 | 0.7 | 0.6 | 0.5 | 0.4 | 0.3 | 0.2 | 0.1 | ≤ 0.0 |
|---|---|---|---|---|---|---|---|---|---|---|
| `#2c75e1` | `#399aeb` | `#4ecef8` | `#60dba3` | `#71e754` | `#f5ff83` | `#dc6c06` | `#ce440f` | `#bb1116` | `#731f1f` | `#8d3163` |

## Typography

- **Font:** EVE Sans Neue, regular, loaded from the EVE shared cache at
  run time. Fallback when the client isn't installed: a plain sans
  (decided by the font loader). Not a monospace font. Use tabular
  figures where numbers line up in columns.
- **Scale**, measured from cap heights, in logical px at scale 1.0:

| Role | Size | Colour | Seen in |
|---|---|---|---|
| detail | 12 | `text` | form labels ("Display Mode"), dense rows |
| body | 13–14 | `text` | values, list rows, tabs, menus, tooltips |
| subtitle | 13 | `text-secondary` | one-line section help |
| header | 18 | `text-strong` | section headers ("Graphic Content Settings"), sidebar nav |
| title | 22 | `text-strong` | window title ("Settings") |

  Rift's scale is 12 / 14 / 16 / 19 / 24. Use it where the
  measurements fall between steps.
- **Weight:** headers are regular weight, not bold. Bold is for names
  inside a sentence ("commanded by **Odyssey2001**").
- **Case:** Title Case, as in EVE, for window titles, tabs, section
  headers, form labels, buttons and menu items ("Reset Graphics
  Settings", "Copy Settings", "Stop EVE Clients"). Sentence case for
  subtitles, help, tooltips and messages ("These settings allow you to
  tweak performance and quality of the rendering").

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
| Context menu item | 22 |
| Gap between sections | 48–64 |
| Sidebar width | about 300 |
| Form label column | about 300, control fills the rest |
| Window header | 40–48 |

## Components

**Window.** Header strip: icon, title (or the tabs themselves as title),
then `⋮`, `—`, `×` on the right. A 1 px divider below. No banner,
no big app name. An action bar at the bottom for window-level buttons,
right aligned.

**Sidebar navigation.** Icon + label at header size. Selected item:
`selected` fill across the row and a 1 px `selected-bar` on its left
edge, text `text-strong`. Sub-items are indented, at detail size.

**Tabs.** Text only. Selected: `text-strong` with a 1 px
`tab-underline`. Others: `text-muted`. No boxes around tabs.

**Section.** Header at 18, then an optional one-line subtitle in
`text-secondary`, then rows. No underline rule under the header.

**Form row.** Label left in the label column at detail size, control
right, filling the width. Controls in a section line up on one edge.

**Dropdown.** `surface-sunken` fill, 1 px `border-field`, value at body
size in `text`, a small `▾` at the right. The bottom-right corner is cut
at 45°, about 6 px. Open: a `surface-popup` list with 1 px
`border-popup`, the current item on `selected-item`. Disabled: same
frame, value in `text-disabled`.

**Button.** 32 px high, 1 px `border-control`, `control-fill`, label in
`text`, an optional icon left of the label. The bottom-right corner is cut
like the dropdown. Primary (one per dialog at most): 1 px
`border-primary` and `primary-fill`. Disabled: border and label at
`text-disabled`, no fill. Labels say what happens ("Log Off Safely"),
not "OK".

**Checkbox.** 16 px square, black fill, 1 px `checkbox-border`, check
mark in `primary`. Label right of it in `text`. Unchecked: the empty
black square.

**Radio button.** Same as the checkbox, but round: 16 px circle,
black fill, 1 px `checkbox-border`. Selected: a 6 px `primary` dot in
the middle. For two to four choices. More than that, use a dropdown.

**Slider.** A 6 px high track across the control column: 1 px
`checkbox-border`, near-black fill (`#0e0e0f`), no filled part. The
handle is a 4 × 8 px `primary` tick. No value shown by default; put a
number input next to it when the exact value matters (frames per
second, pixels). Disabled: the handle at primary 45% and the label in
`text-disabled-label`.

**Text input.** Like the dropdown frame. Placeholder in
`text-secondary`. A search field has a magnifier on the left and a
clear `×` once it has text. Number inputs get a small up/down spinner.

**Context menu.** `surface-menu`, items at body size 22 px high, an
optional icon column on the left, `›` for submenus, separators as 1 px
`divider`. A dangerous item carries a `warning` icon.

**Tooltip.** `surface-tooltip`, title in `text`, details in
`text-secondary`, 8–12 px padding, no border.

**List and table.** 22–24 px rows, column headers in `text-secondary`
with a small sort caret, hover `hover`, selection `selected`. Rows may be
tinted to mean something (standings). Numbers right aligned.

**Tree.** Chevron, folder icon, label. Children indented 16 px.

**Dialog.** Icon + question as title ("Join Fleet?"), body in `text`,
then a full-width row of buttons at the bottom, the safe choice as the
primary.

**Help.** A small round `?` icon next to a header opens a tooltip with
the long explanation.

## Map

Black background. Systems are grey discs (`#878787`) with a dark ring.
Gates are grey lines (`#767674`), with dashes for jumps out of the
region. System names are small `text`, followed by the security
status in its security colour. Colour on a system means data (jumps,
kills, our characters), never decoration. Our own choice, not taken
from EVE: our characters' systems are marked in the theme accent.

## Accessibility (where we go beyond EVE)

EVE barely marks keyboard focus: the search field looks the same
focused or not. Dopamisk must be usable from the keyboard, so:

- Every focusable control shows focus with a 1 px `border-primary`
  outline, distinct from hover.
- Text meant to be read keeps a contrast of at least 4.5 against its
  surface. `text-disabled` and decorative caps labels are exempt.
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
| Section headers bold, in the accent, underlined | Regular, `text-strong`, no rule |
| Selected sidebar item filled with the accent, dark text | `selected` tint, 1 px bar, light text |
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

- **Mechanical, in `scripts/check.sh` and unit tests:** colours, sizes
  and fonts come only from the theme module; a test checks the contrast
  of each text token on each surface it's used on.
- **Judgement, by the `ui-reviewer` agent:** given a diff and a
  screenshot of the changed window, it compares against this document
  and the reference screenshots, and reports drift: density, hierarchy,
  alignment, component style, missing states, wording. It doesn't edit.

## Decided

- Title Case for labels, as EVE does (2026-12-17).
- Dopamisk follows the main character's EVE colour theme, one theme for
  the whole UI (2026-12-17).
- Dopamisk follows "Only tint active window's background"; it ignores
  "Match theme to active ship" (2026-12-17).
- No compact mode for now (2026-12-17).

## Open questions

1. The name of the 4th theme key.
2. The IDs of Amarr, Caldari, Carbon, Gallente, Minmatar and ORE. After
   the eight switches EVE saved the file once, so only the last ID
   (SOE) was kept: switch to one preset, wait until the file changes,
   read it, then the next.
