# Mining sources

The map can show where there's something to mine: **Map Filter → Mining**. EVE's
API doesn't say which ore and ice sites are where, so Dopamisk takes them
from what you can see yourself:

- [what you copy](#what-you-copy) in the game, or from a page,
- [a web page](#a-web-page) with the timers of mining sites, such as your
  alliance's,
- [a data address](#a-data-address-json), if whoever runs the website offers
  one.

Websites are set up in Dopamisk's settings, under **Mining**. If you run one
yourself, see [For those who run a website](#for-those-who-run-a-website).

A site is on the map once, whoever knows of it: a website may call it by the
sovereignty hub's upgrade ("Mexallon Prospecting Array 3"), the Probe Scanner
by its own name ("Large Kylixium Deposit"), and Dopamisk shows the latter. On
a system's card, small icons after a site's state show who knows of it: three
circles for your scan, a globe for a website or a table copied from one. If
they don't agree, the newest word counts and its icon is the bright one; point
at them for what each says, a hub too.

Nobody tells when a mined out site is back: once its time is over, Dopamisk
shows it as available again and says "back by now", as nobody has seen it yet.
"Back in 4h 21m at most" means that nobody said when it was mined out: it can
be sooner. And "could be there" means that the system has the site, but not
whether it's mined out: these systems have a hollow dot. If everything in a
system is mined out, its dot is dim. Point at the system to see when its sites
are back.

## What you copy

Nothing to set up. Copy, and it's on the map:

- **Probe Scanner results**: click one, `Ctrl+A`, `Ctrl+C`. The ore and ice
  sites go on the map, in the system your character is in. If Dopamisk can't
  tell which that is, it asks you in the Mining window. They count for a day. If
  you copy the whole list, with its signatures or other sites, what a website
  or a hub has there and your scan hasn't is "Not in your scan 5m ago". A copy
  with ore sites only says nothing of others: it may be some rows, or your
  filter.
- **The upgrades of a sovereignty hub**, copied in its window: those that
  make mining sites. An upgrade doesn't say whether its site is mined out, so
  these systems have a hollow dot, "Upgrade installed". They count until you
  copy that hub again.
- **A table from a web page**: select it with the mouse, or all of the page
  with `Ctrl+A`, and copy. That's enough if you only look at it now and then.
  It counts for a week. A table is taken as a whole or not at all, so that a
  few of its sites never look like all there are. If Dopamisk can't read all
  of it, or it has rows that aren't about ore, ice or gas, a notification
  says so: set the page up with **New Website** instead, as below.

All of it is in the **Sites** tab of the Mining window, with what websites
tell, the nearest system first. What you copied can be removed there: a site
with its ×, or right-click it for all that you copied in its system. **Undo**
takes back the last copy or removal, for ten minutes. **Take Copied Mining
Data**, in the settings under **Mining**, switches it off.

## A web page

Dopamisk can't log in to a website for you, and doesn't want to. Your browser
is logged in already, so a small script there sends the page's tables to
Dopamisk each time you open the page, and when they change.

![A page with mining timers](images/mining-page.png)

1. In Dopamisk's settings, under **Mining**, press **New Website**. Paste the
   address of the page with the table, and give it a name.

   ![Adding the page](images/mining-add.png)

2. Add an extension that runs userscripts to your browser, if you have none.
   [Violentmonkey](https://violentmonkey.github.io/get-it/) is the one that
   was tried, in Firefox 162 and Chromium 159. In Chromium, Chrome, Edge and
   the like you also have to allow it: open the extension's details and
   switch on **Allow User Scripts**.
3. Press **Copy Script**. In the extension, make a new script, replace all
   that's in it with what you copied, and save it.
4. Open the page, or reload it. Dopamisk shows what it read:

   ![What the page said](images/mining-answered.png)

   If a column was taken for another, or a word such as "Dug" isn't
   understood, put it right under **Change Columns**. It doesn't matter what
   the columns are called, in which order they are, or in which language.
5. Press **Add Website**.

From then on it's enough to look at the page as you always do. Dopamisk has
what the page said when you last had it open: leave it open in a tab to stay
up to date, if it updates by itself. It counts for a week.

### What the script does

- It runs on that one page, and nowhere else on the website.
- It sends the text in the page's tables, all of them, without the buttons,
  forms and fields in their cells. Dopamisk keeps the one with the sites. The
  script doesn't look at cookies, at the rest of the page or at who's logged
  in.
- It sends to your own computer (`127.0.0.1`, port 17866), and nowhere else.
  Dopamisk only listens there while a page is set up and not paused, or while
  you're setting one up.
- It sends there whether Dopamisk runs or not, and can't tell who listens. If
  others have accounts on the same computer, switch the script off in the
  extension while you don't use Dopamisk.
- It never clicks, changes or posts anything.
- The key in it lets it send sites to Dopamisk, and nothing more. Still,
  don't share the script: the other one would have your key. Everyone can
  make their own.

### When updates stop

The settings say when each website was last heard, and what's wrong. What it
said before stays on the map until it's too old.

| What it says | What to do |
|---|---|
| The page has no table. Are you logged in there? | Open the page and log in. |
| No column has the names of systems, or of sites | The page changed, or it's another page. If the table is there, press **Edit** (the pencil) and choose the columns. |
| Open the page to update it | It hasn't been open for a day. If opening it changes nothing, see below. |
| Another program uses port 17866 | Is Dopamisk running twice? Dopamisk tries again by itself. |

If you open the page and nothing arrives:

- Is the script there and switched on in the extension? Its icon shows how
  many scripts run on the page.
- In Chromium and the like, is **Allow User Scripts** still on?
- Has the page another address now? Then set it up again with that one.
- If the browser asks whether the extension may reach `127.0.0.1` or your
  local network, allow it: that's Dopamisk.
- Press **Edit** (the pencil), then **Copy Script**, and replace the script in the
  extension. The old one stops working once you press **Save**.

## A data address (JSON)

Some websites may offer the same sites for programs, at an address of its
own, often with a key. Ask whoever runs it. In **New Website**, choose **Data
Address (JSON)**, paste both, press **Check** and then **Add Website**. Nothing has
to be open in your browser: Dopamisk asks every five minutes while it runs.

The key is kept in your system's keyring, not in a file, and is sent to that
website only: if you change the address to another one, Dopamisk asks for its
key again. Removing the website deletes the key. If that doesn't work, the
settings say so, and what it's called in the keyring. If the keyring is locked, the settings
say so, with a button to unlock it.

## For those who run a website

### A page

A page works as it is if it has a table (`<table>`) with a row per site, with
the system in one cell and the site's name in another, as they're called in
the game, in any of its languages. Better still with:

- a status, such as "available" or "mined out",
- how long until it's back ("4h 21m", "04:21:00") or when that is
  ("2026-12-19 04:21"; without a time zone it's taken as EVE time),
- how long the site takes to come back.

### JSON

Answer a `GET` with this, over HTTPS:

```json
{
  "dopamisk_mining": 1,
  "sites": [
    {
      "system": "HED-GP",
      "site": "Large Veldspar Deposit",
      "status": "mined",
      "back": "2026-12-19T04:21:00Z",
      "respawn_minutes": 600,
      "seen": "2026-12-17T18:21:00Z"
    },
    {
      "system": 30001161,
      "site": "Blue Ice Belt",
      "status": "available"
    },
    {
      "system": "J105934",
      "site": "The Big Cloud",
      "kind": "gas"
    }
  ]
}
```

| Field | |
|---|---|
| `dopamisk_mining` | The version of the format: `1`. |
| `system` | The system's name, or its ID in EVE. |
| `site` | The site's name in the game, in any of its languages. |
| `status` | `available` or `mined`. Left out: the system has the site, and you don't know whether it's mined out. |
| `back` | When a mined out site is back, in ISO 8601. Optional. |
| `respawn_minutes` | How long it takes to come back. Optional. If you don't have `back`, it's worked out from this and `seen`, as the latest it can be. |
| `seen` | When someone last saw it like that. Optional: without it, it's now. |
| `kind` | `ore`, `ice`, `mercoxit` or `gas`. Only for a site whose name the game doesn't have: without it, such a site is left out. |

List all the sites you know each time: one that isn't in the answer any more
goes from the map. A site that can't be read is left out, and the others
still count. Other fields are ignored, so you can add your own.

The rules:

- **HTTPS only.** Redirects aren't followed, as the key mustn't go elsewhere.
- **The key** is whatever you give each player, sent as
  `Authorization: Bearer KEY`. Give each their own, so that you can take one
  back. Answer `401` or `403` to a wrong one, and the player is told. Without
  a key nothing is sent.
- **How often:** every five minutes at most, for each player with Dopamisk
  running. Send an `ETag` and you'll get it back as `If-None-Match`: answer
  `304` with nothing in it if nothing changed. To be asked less often for a
  while, answer `429` or `503` with `Retry-After` in seconds.
- **Size:** 1 MB at most.
- The `User-Agent` is `dopamisk`. Nothing about the player or their
  characters is sent.
