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

EVE login

- [ ] keep: log in with EVE, per character, for what needs it: undocked
  pilots, EVE notifications, contact labels and standings

## 2. Intel Reports

The messages of the intel channels, with what was recognised marked.

- [x] keep: systems, ships, pilots and the rest stand out in the message
- [x] keep: time, and optionally reporter, channel and region
- [x] keep: jumps from your nearest character to each system
- [x] keep: show one channel only; search
- [x] keep: newest first or last; compact rows
- [ ] keep: a message that set off an alert is highlighted
- [ ] later: pilots' corporation, alliance and portrait
- [ ] later: standings (needs an EVE login)

## 3. Intel Feed

What's known now, one row per system.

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

- [ ] keep: intel reports pilots, ships, chosen pilots or ship classes,
  a gate camp, bubbles, a wormhole, an ESS or a skyhook
- [ ] keep: near a chosen system, or one or any of your characters, from
  and to a number of jumps
- [ ] keep: a chat message, by channel, sender and text
- [ ] keep: in combat, attacked, scrambled, decloaked, combat over, out
  of charges, invited to a conversation, asteroid depleted
- [ ] later: any line of the game log you choose
- [ ] keep: only undocked characters; EVE notifications; contact labels
  (all need an EVE login)
- [ ] later: planetary industry, Jabber

Then

- [ ] keep: a desktop notification; a sound, built in or your own
- [ ] change: a notification of our own, in EVE's style, over the game
- [ ] keep: don't repeat for a time you choose
- [ ] later: phone notifications

Managing them

- [ ] keep: each rule reads as a sentence, and can be switched off
- [ ] keep: groups, switched on and off together
- [ ] change: the Threats watchers show beside the rules

## 5. Map

Dopamisk has a region map (`dopamisk map`) with your characters on it.

- [x] keep: intel on each system, coloured by how recent it is and
  counted; its details on hover, or shown by themselves for a while
- [x] keep: all of New Eden, regions in tabs, search
- [x] keep: the systems around a character, by distance
- [x] keep: system colours by security, hostiles, jumps, kills, NPC
  kills and sovereignty
- [x] keep: jump range from a system or character
- [ ] later: markers; Ansiblexes as connections; Thera and Turnur;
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
- [x] keep: totals by alliance and corporation
- [x] keep: d-scan by ship class and ship, structures, and the rest
- [x] keep: several scans in tabs; sort; choose and order the columns
- [x] keep: leave out your own characters and those you name
- [x] keep: share a scan as an image; affiliates; faction warfare

## 7. Dock

Not from Rift: the sidebar as EVE's Neocom, opening every window.

- [ ] off (a window, as now), or docked left or right of a chosen screen
- [ ] a click opens, focuses or closes a window; open ones are marked
- [ ] Hyprland, Sway and KDE Plasma; a window elsewhere, as GNOME and X11
  have nothing to dock it with
