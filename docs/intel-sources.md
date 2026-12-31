# Intel sources

Some corporations and alliances keep a character in the systems that matter to
them, and have a website that shows who is in Local there. Such a website can
tell Dopamisk as well: Dopamisk calls such a website an intel watcher. Intel
channels and zKillboard bring intel reports, what somebody wrote or a kill; a
watcher says who is in Local now. The map has a tower, the watchers' icon, by
each of these systems:

- **its eye open**: somebody watches it, and no hostile is in Local now,
- **its eye full**, in red: hostiles are there now, with how many beside it,
- **the tower crossed out**: who is there now isn't known. Nobody could read
  Local for a minute or more, or the website stopped telling of it, or
  somebody was reported there since. It does not mean that the system is
  clear.

A system without a tower isn't watched by anyone Dopamisk knows of. All of New
Eden seen from afar has rings around systems with hostiles, and a tower only
where a system's name is shown.
A system's card on the map says when Local was last read, who was in it, and
which watcher says so. When the read is old,
the card still lists those it named, with its age, even if somebody else is
reported there. They go when Local is read again, when the system is said to be
clear, when they're seen elsewhere or lose their ship, or when intel's time is
over. When the watcher says what a pilot flies, the ship is
on their row and counted as a report's would be, and it's the last ship
they were seen in, for as long as Intel's **Remember Ships For** says. The systems with somebody in Local are also in
Intel's **Systems**, over the map, with a tower before the watcher's name,
and its **Sources** list, under Intel Watchers, can leave one out. An
[alert](#alerts) can tell you what they see.

## Setting one up

Ask whoever runs the website for its address and how to log in. In Dopamisk's
settings, on the **Intel** tab, under Intel Watchers, press **New Watcher**,
paste the address, choose Key or Cookie in **Log In With**, paste it, press
**Check**, then **Add Watcher**.

- **Key**: a key the website gives you. Paste it in **Key**. It's sent as
  `Authorization: Bearer KEY`. Only take one that can read this intel and
  nothing else, never one that can act for your account.
- **Cookie**: for a website that has no keys, only a page you log in to. Log
  in there with your browser, open its developer tools (F12), then
  **Storage** (Firefox) or **Application** (Chrome), then **Cookies**, and
  copy the value of the website's cookie. Paste it in **Cookie Value**. Its
  name is often `session`; if it's another, write it in **Cookie Name**. It's
  sent as `Cookie: NAME=VALUE`, as your browser sends it.

A cookie is your whole login: whoever has it can do on the website all that
you can, until it expires. Dopamisk only reads with it, but keep it as you
would a password, and only for a website you trust.

- The key or cookie is kept in your system's keyring, not in a file, and is
  never shown again: the form says it's **Saved**, with **Replace** to paste
  another. It's sent to that website only, the address's scheme, host and
  port: if you change the address to another website, Dopamisk asks for one
  again. Removing the watcher deletes it from the keyring.
- Many websites send your cookie anew with their answers, so that it doesn't
  expire while you use them. Dopamisk takes the new one, as a browser does,
  and so stays logged in while it asks. If the website then refuses the new
  one, the one before is tried again. Once a new one has worked, it takes the
  old one's place in the keyring: every ten minutes at most, and when you
  choose **Quit**. `dopamisk stop` and `dopamisk restart` don't wait for
  that, nor does Quit for a slow keyring: up to ten minutes of new cookies
  can be lost then, and a website that no longer takes the older one asks
  you to log in again. One that cancels the old cookie at every answer does
  so after each restart: a key is better there. Other cookies the website
  sends are ignored.
- A cookie's value can't have a `;`, nor a line break: Dopamisk says so
  instead of sending it.
- What a watcher saw in the last hour is kept in
  `~/.local/state/dopamisk/intel-last-hour.json`, so that **Messages** still
  lists it after a restart. It has the watcher's name, the systems, and the
  hostiles who were in Local. Only your user can read the file.
  [Your data](https://jtheoof.github.io/dopamisk/data.html) says what else is
  in it.
- The names it sends are looked up in EVE's API, and the pilots you look at on
  zKillboard, as with those from intel channels. Who a name is, but not where
  they were, is kept in `~/.cache/dopamisk/pilots.json`, and who they fly
  for and their portraits beside it, as for those.
- The address is in `config.toml`, as plain text. A key belongs in **Key**, not
  in the address.
- **Pause** stops asking until you press **Resume**.

Which systems are watched is a secret of those who watch them: mind who you
show your map to.

Intel's **Messages** has a line each time who is in Local changes: when hostiles
come or leave, when the system is clear again, and when it can't be seen any
more. You also get a line for who was there already when Dopamisk started, and
for what changed while the website didn't answer, but no alert goes off for
those. Each line stays for an hour. It has a bell if an alert went off for it.
To leave a watcher out, untick it in **Sources**, under Intel Watchers.

### Alerts

On **Alerts**, **New Alert**, pick **Intel Watchers See**. It goes off when
any of what you tick happens, in a system near your characters or near a
system you choose:

- **Hostiles Appear**: a hostile is in Local where there was none,
- **A Hostile Joins**: a hostile who wasn't there comes where others are, by
  name,
- **At Least** so many **Hostiles** are there, where fewer were,
- **Clear Again**: no hostile is there any more,
- **Watcher Goes Blind**: Local there wasn't read for 2 minutes, while EVE
  runs. One late answer isn't that, nor is being logged out: Dopamisk tells you
  that already.

The first three are for any pilot, those you name, or ships of the classes
you choose when the website says what they fly. Your friends never count, nor
are they counted. **Which Watchers** is all of them, those you add later too,
or those you tick.

Not every system a watcher watches has to alert. In its form, under
**Systems**, untick those that don't: they're listed by region, with **All**
and **None** for a region or for all those shown, and a search. A system it
starts to watch later alerts. The map and Intel still show all of
them. To turn one on or off at once, click the bell on its card on the map,
or at the end of the watcher's line in Intel's **Systems**, over the map (point at the row
to see it): crossed out, the system doesn't alert.

- What a watcher says when Dopamisk starts, when you log in again, when EVE
  wasn't running, or after it failed, is where things stand: no alert.
- Each change alerts once. A pilot who left and comes back within 10 minutes
  doesn't count again, nor does a system that was out of the answer for a
  while with the same pilots in it.
- After an alert, the same kind of change in the same system waits as long as
  the alert's pause says (a minute by default); a system clear again doesn't
  hold back hostiles coming back.

### How often

A website is asked only while an EVE client runs, one question at a time.
**Ask Every**, in its form, says how often: **Default** is as often as a
website in Dopamisk's format says (every 5 seconds if it doesn't), or every 4
seconds in the streams format.
Whatever you choose, Dopamisk never asks more often than every 2 seconds, nor
than the website says.

When it fails, Dopamisk waits twice as long as usual, then twice that each
time again, up to 2 minutes, each time a little less by chance, so that many
don't ask at once. Once it answers, it's asked as often as before. One that
asks to be left alone with `Retry-After` is, for a day at most.

### When it logs you out

A cookie expires, for one when Dopamisk wasn't running for too long, and a
key may be taken back. When the website refuses it
(`401` or `403`), or, with a cookie, sends Dopamisk to its login page (a
redirect), the watcher is logged out, and Dopamisk stops asking it. You're
told once, on a card over the game and in the Intel window's Messages, each
with **Log In Again**. It opens the watcher's form with its field empty and
ready: paste a new key or cookie, press **Check**, then **Save**. Messages
says when it's logged in again. Pressing **Check** without pasting anything
asks again with the saved one, for when the website refused it by mistake.

## For those who run a website

Dopamisk reads two formats, and tells them apart by themselves: its own,
below, and [streams](#streams), for a website that already has it.

Answer a `GET` with this, over HTTPS
([the same as a file](intel-sources.example.json)):

```json
{
  "dopamisk_intel": 1,
  "now": "2026-12-21T16:05:29Z",
  "every": 5,
  "watched": [
    {
      "system": "HED-GP",
      "read": "2026-12-21T16:05:25Z",
      "pilots": [
        { "name": "Ana Prime", "id": 1001, "since": "2026-12-21T16:04:50Z", "ship": "Sabre" },
        { "name": "Bob Prime" }
      ],
      "others": 1
    },
    {
      "system": 30001158,
      "read": "2026-12-21T16:05:27Z",
      "pilots": []
    },
    {
      "system": "V-3YG7",
      "read": "2026-12-21T15:52:10Z",
      "pilots": []
    }
  ]
}
```

| Field | |
|---|---|
| `dopamisk_intel` | The version of the format: `1`. |
| `now` | The time on your server as you answer, in ISO 8601, with its seconds: in UTC, or with an offset. It has to be there. The other times are measured from it, so a wrong clock on either side does no harm. |
| `every` | The fewest seconds to wait before asking again, from 2 to 60. Optional: without it, 5. A player may choose to be asked less often. |
| `watched` | Every system that somebody watches, each time, also those with nobody in them. |

Of each watched system:

| Field | |
|---|---|
| `system` | The system's name, or its ID in EVE. |
| `read` | When Local was last really read there, written as `now` is. If your reader fails, **leave it as it was**: that's how Dopamisk knows. |
| `pilots` | The hostiles in Local whose names you're sure of. An empty list says that there are none, so it can't be left out. |
| `others` | How many more hostiles there are, whose names you aren't sure of. Optional. |

Of each pilot:

| Field | |
|---|---|
| `name` | The pilot's name, as in the game. |
| `id` | Their character ID. Optional, but it saves looking the name up. |
| `ship` | The ship they fly, by its English name or its type ID, if you know. Optional. |
| `since` | When they came in. Optional. Dopamisk doesn't use it yet. |

What counts:

- **Quiet is not clear.** A read that's 60 seconds old counts as unknown, and
  so does a system that isn't in the answer any more. Dopamisk never shows
  either as empty.
- **Clocks have to agree on your side.** If `read` comes from another computer
  than `now`, set both by the network. A `read` more than 5 seconds after `now`
  can't be true, so the system is left out, and unknown.
- **Only hostiles.** Leave out friends, and whoever is watching: nobody has to
  know who that is. Dopamisk goes by the player's own standings from there, so
  one of them may still be shown as friendly.
- **No guesses.** A misread name can be somebody else's. Count such a pilot in
  `others`.
- Each answer replaces the last one: who was in a system and isn't in its
  `pilots` any more has left.

A system that can't be read, or has no `read` or no `pilots`, is left out, and
the others still count. A pilot whose name can't be read counts as one of the
`others`. Other fields are ignored, so you can add your own.

The rules:

- **HTTPS only**, also on your own computer: a port of it may be anybody's
  while your website isn't running there. Redirects aren't followed, as the
  key mustn't go elsewhere. With a cookie, one means the player is logged
  out.
- **The key** is whatever you give each player, sent as
  `Authorization: Bearer KEY`. Give each their own, so that you can take one
  back, and let it read this and nothing else. Answer `401` or `403` to a wrong
  one, and the player is told. Without a key nothing is sent.
- **Or a cookie**, if your website has its own login: the player copies its
  value from their browser, and it's sent as `Cookie: NAME=VALUE`, nothing
  else with it. To renew it, send it with `Set-Cookie` in an answer (`200` or
  `304`), with the same name: the new value is used from then on. One that's
  empty or expired, or whose `Domain` or `Path` isn't for this address, is
  ignored. Answer `401` or `403` once it expired, or redirect to your
  login page, and the player is told to paste a new one. A key is better: a
  cookie is all of a login.
- **What a player may see** is up to you: a key can have its own systems.
- **How often:** as often as `every` says, or less often if the player chose
  so, for each player with an EVE client running, and less while you answer
  with errors (see [How often](#how-often)). Send an `ETag` and you'll get
  it back as `If-None-Match`: answer `304` with nothing in it if nothing
  changed. The reads grow older then, so it's for an answer that really is the
  same. To be left alone for a while, answer `429` or `503` with `Retry-After`
  in seconds.
- **No caches in between:** send `Cache-Control: no-store`.
- **Size:** 4 MiB, 500 systems and 200 pilots in each at most. Of all systems
  together, 2000 pilots. Pilots past that are only counted, and systems past
  that are left out. Of the names without an `id`, 300 are looked up in ten
  minutes, and the others are only counted.
- The `User-Agent` is `dopamisk`. Nothing about the player or their characters
  is sent.

### Streams

The second format lists the systems a website watches as `streams`, each
with what it knows of its Local: whether hostiles are there, how long ago it
was read, and who they are. A website that keeps such a list already may
answer with it. Dopamisk reads this much of it, and ignores the rest:

```json
{
  "streams": [
    {
      "name": "HED-GP",
      "condition": "cyno",
      "live": true,
      "local": { "status": "ok", "age_s": 4, "counts": { "red": 2, "neut": 1 } },
      "pilots": [
        { "name": "Ana Prime", "character_id": 1001, "flies": { "name": "Sabre", "type_id": 22456 } },
        { "name": "Bob Prime", "standing": "red" },
        { "name": "Cleo Prime", "standing": "blue" }
      ]
    },
    { "name": "GE-8JV", "condition": "green", "live": true, "local": { "age_s": 2 } },
    { "name": "SV5-8N", "condition": "unknown", "live": false }
  ]
}
```

Of each stream:

| Field | |
|---|---|
| `name` | The system's name (or `system`). |
| `condition` | `green` or `clear` when nobody is in Local. When hostiles are: `red`, `neut`, `cyno`, `hostile`, `blops`, `enemy`, `danger`, or a word that starts with one of them. Another word, or none, counts as hostile when `pilots` or `counts` say a hostile is there; otherwise the system is unknown, and left out. |
| `live` | `false` when the stream isn't read now. Without `age_s` the system is then unknown. |
| `status` | In `local` or in the stream. `idle`, `off`, `unread`, `unconf` or `nolist` say that Local isn't read now: the system is unknown, whatever else is said. |
| `age_s` | How many seconds ago Local was read, in `local` or in the stream. Without it, now. |
| `counts` | In `local` or in the stream: `red` and `neut`, how many hostiles and neutrals are in Local, named or not, or `hostiles`, all of them. |
| `pilots` | Who they are: `name`, and if you know `character_id` (or `id`) and the ship they fly, `flies` (or `ship`), by its English name or its type ID, or as an object with `type_id` or `name`. Leave out friends, or mark them with `standing` or `kind` `blue`, `friend`, `friendly` or `ours`, or `"ours": true`. A `standing` of `red` (or `bad`, `terrible`, `enemy`) or `neutral` (or `neut`, `none`) tells reds from neutrals in alerts and Messages until EVE says what they are. |

A hostile stream has as many in Local as `counts` says, or as it names if
that's more, and one at least. Dopamisk doesn't tell a cyno or black ops
apart yet: they're hostiles like the others. When a stream is left out, it
says why on its standard error, once until that changes.

Dopamisk takes no `every` from this format: it's asked every 4 seconds, or
as the player chose, and `Retry-After` is followed.

Read as coming from strangers: a name or a word longer than 64 characters
is left out, and so is a pilot whose name can't be one. Past 50 pilots in a
stream, the others are only counted. The same limits as above count for the
rest: 4 MiB, 500 streams. Other fields are ignored.

### Later: reports

What's said in intel channels is meant to come in the same answer one day, as
`reports`. Dopamisk ignores it for now, so it does no harm to send it already,
but it may still change:

```json
"reports": [
  {
    "id": "r7",
    "time": "2026-12-21T16:01:00Z",
    "system": "GE-8JV",
    "pilots": [{ "name": "Cleo Prime" }],
    "others": 3,
    "ships": ["Sabre"],
    "clear": false
  }
]
```
