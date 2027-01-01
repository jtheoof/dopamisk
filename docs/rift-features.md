# Rift features

What Dopamisk takes over from [RIFT](https://riftforeve.online/), by
Nohus, rewritten in Rust on gpui. One section per feature, in the order
they're built. Its code is used under the MIT licence, with Nohus's
permission (see `LICENSE.md`).

Each line is one behaviour:

- `[ ]` not done, `[x]` done **and tried in the game**;
- **keep**: as in Rift. **change**: ours differs, and says how.
  **later**: not in the first version. **drop**: not wanted.

The marks are proposals until the maintainer has gone through a section,
which happens before its work starts. Looks and behaviour follow
[design.md](design.md), not Rift.

## 1. Intel base

No screen: what the others read.

Chat logs

- [x] keep: follow every channel of every character, as it's written
- [x] keep: a message seen by several characters counts once
- [x] keep: settings for the intel channels: a name, and a region or all
  of them, which settles names that could be two systems
- [x] change: pick a channel from those found in the logs, or type it

Reading a message

- [x] keep: systems, also shortened or misspelt ones
- [x] keep: ships, plurals and nicknames, with how many ("3x Sabre")
- [x] keep: pilots, looked up by name in EVE's public API and remembered
- [x] keep: numbers ("+5", "=12"), clear, no visual, spike, gate camp,
  bubbles, combat probes, wormhole, ESS, skyhook
- [x] keep: gates and Ansiblexes, "jumped to", kill links, questions
- [ ] later: d-scan links (dscan.info, adashboard.info)

What's known of each system

- [x] keep: a new report of a system replaces the last one; a pilot seen
  elsewhere has moved; a pilot killed is gone
- [x] keep: "clear" clears a system, and shows that it was
- [x] keep: an answer is read with the question before it
- [x] keep: intel expires after a time you choose
- [x] keep: kills from zKillboard as intel (the Feed shows them)
- [x] not from Rift: after a start, what's known is what it would be if
  Dopamisk had been running

EVE login

- [x] not from Rift: a window with the projects of your characters'
  corporations, as the game's Opportunities
- [x] not from Rift: a window with the contracts of all your characters
- [x] keep: log in with EVE, per character, for what needs it: undocked
  pilots, EVE notifications and standings
- [ ] keep: contact labels

## 2. Intel Reports

The messages of the intel channels, with what was recognised marked.

- [x] keep: systems, ships, pilots and the rest stand out in the message
- [x] keep: time, and optionally reporter, channel and region
- [x] keep: jumps from your nearest character to each system
- [x] keep: show one channel only; search
- [x] keep: newest first or last; compact rows
- [x] keep: a message that set off an alert is highlighted
- [ ] later: pilots' corporation, alliance and portrait
- [ ] later: standings (needs an EVE login)

## 3. Intel Feed

What's known now, one row per system: the tab Now of Dopamisk's Feed.

- [x] keep: what's there, how long ago, and cleared systems
- [x] keep: sort by time or by distance
- [x] keep: only systems within 3, 5, 7 or 9 jumps, or in your
  characters' regions
- [x] keep: show or hide pilots and ships, and other intel
- [x] keep: search; compact rows
- [x] keep: a click shows the system on the map
- [x] keep: kills; only the regions open on the map
- [x] keep: wormhole and abyssal space filters

## 4. Intel Alerts

Rules you write: when this happens, do that. They work with every
window closed.

When

- [x] keep: intel reports pilots, ships, chosen pilots or ship classes,
  a gate camp, bubbles, a wormhole, an ESS or a skyhook
- [x] keep: near a chosen system, or one or any of your characters, from
  and to a number of jumps
- [x] keep: a chat message, by channel, sender and text
- [x] keep: in combat, attacked, scrambled, decloaked, combat over, out
  of charges, invited to a conversation, asteroid depleted
- [ ] later: any line of the game log you choose
- [x] keep: EVE notifications, by group or kind (needs an EVE login)
- [x] not from Rift: a window that lists all that EVE told your characters
- [x] keep: only undocked characters (needs an EVE login)
- [ ] keep: contact labels (needs an EVE login)
- [ ] later: planetary industry, Jabber

Then

- [x] keep: a desktop notification; a sound, built in or your own
- [x] change: a notification of our own, in EVE's style, over the game
- [x] keep: don't repeat for a time you choose
- [ ] later: phone notifications

Managing them

- [x] keep: each rule reads as a sentence, and can be switched off
- [x] keep: groups, switched on and off together
- [x] change: the Threats watchers show beside the rules

## 5. Map

Dopamisk has a region map (`dopamisk map`) with your characters on it.

- [x] keep: intel on each system, coloured by how recent it is and
  counted; its details on hover, or shown by themselves for a while
- [x] change: a reported wormhole stays for up to a day, also over a
  restart, or until somebody says that it's closed
- [x] not from Rift: wormholes in the Probe Scanner's results or a d-scan
  you copy, and those your characters jump through
- [x] not from Rift: the hostiles in your own Local, while an alert
  watches it
- [x] keep: all of New Eden, regions in tabs, search
- [x] keep: the systems around a character, by distance
- [x] not from Rift: the same systems in a row per jump, with the way to
  hostiles lit
- [x] keep: system colours by security, hostiles, jumps, kills, NPC
  kills and sovereignty
- [x] not from Rift: pods destroyed
- [x] keep: jump range from a system or character
- [ ] keep: a popup over a system with intel: pilots with portrait, alliance
  and ticker, ships, the gate they're at; a click opens zKillboard
- [ ] not from Rift: pilots' tags, the system's worst one, and how
  dangerous they are, from zKillboard
- [ ] change: the ships around a system with intel, by class as in EVE's
  overview; they turn while it's fresh, where Rift's always do
- [ ] not from Rift: each part of the popup can be switched off
- [ ] not from Rift: popups can be closed, and fade before they go; the
  legend can be switched off
- [ ] not from Rift: what one of my alerts asks for has a bell
- [ ] not from Rift: all intel opens popups, or only what an alert asks
  for
- [ ] not from Rift: start an alert for a system from its details
- [ ] change: what was reported lately is a list over the map, with a count
  of what's new, instead of Rift's panel of notifications
- [x] Ansiblexes as connections
- [ ] later: markers; Thera and Turnur;
  storms, incursions, sovereignty upgrades, skyhooks
- [ ] later: assets, clones and standings (need an EVE login)
- [ ] later: industry indices, planetary industry, asset safety

## 6. Intel Scanner

Copy pilots from Local, or a d-scan, and see who and what they are. It
asks EVE's public API and zKillboard about the pilots copied.

- [x] keep: opens by itself when a pilot list or a d-scan is copied
- [x] keep: pilots with age, corporation, alliance, security status
- [x] keep: zKillboard's danger, gang, solo, kills and losses, ships flown
- [x] keep: likely cynos and fleet commanders
- [ ] change: tags by zKillboard's own rules, in its colours, instead of
  Rift's
- [x] keep: totals by alliance and corporation
- [x] keep: d-scan by ship class and ship, structures, and the rest
- [x] keep: several scans in tabs; sort; choose and order the columns
- [x] keep: leave out your own characters and those you name
- [x] keep: share a scan as an image; affiliates; faction warfare
- [x] not from Rift: leave out your fleet, group size and space as bars, fold
  the parts of a d-scan

## 7. Dock

Not from Rift: the sidebar as EVE's Neocom, opening every window.

- [x] off (a window, as now), or docked left or right of a chosen screen
- [x] a click opens, focuses or closes a window; open ones are marked
- [x] only on workspaces with an EVE client, on Hyprland and Sway
- [x] Hyprland, Sway and KDE Plasma; a window elsewhere, as GNOME and X11
  have nothing to dock it with
