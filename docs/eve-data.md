# EVE's game data

Dopamisk has New Eden's systems and EVE's item types built in, for the
map and for reading intel and d-scans, the places to mine, and the groups
an overview lists. They're generated from CCP's
Static Data Export (SDE) by `scripts/eve-data.py` and committed in
`assets/eve/`, so a build needs no network. This page says where the data
comes from and how to update it after an EVE patch.

## Source

The SDE API: <https://sde.evetech.net/tranquility/latest/>, documented
at <https://developers.eveonline.com/docs/services/static-data/>.
`latest/` answers with the current release (`release`, `buildNumber`).
These tables are used, as JSON Lines:

- `mapRegions`: `regionID`, `name.en`
- `mapSolarSystems`: `solarSystemID`, `name.en`, `regionID`,
  `constellationID`, `securityStatus`, `position`, `position2D`
- `mapStargates`: `solarSystemID`, `destination.solarSystemID`
- `types`: `typeID`, `name.en`, `groupID`, `published`, `volume`,
  `packagedVolume`, `mass`
- `npcStations`: `stationID`, `solarSystemID`
- `groups`, `categories`: their IDs and `name.en`
- `dungeons`: `dungeonID`, `archetypeID` and `name` in every language, of
  the archetypes to mine in (ore anomalies, hidden belts, ice belts)

`position2D` is CCP's schematic 2D layout of the map, the one the game
shows, not a projection of the 3D `position`. Only known space has one.

The names of the NPC stations come from ESI, EVE's public API, as they
aren't in the SDE.

The SDE page states no licence of its own. CCP publishes the SDE for
third-party tools, and Rift ships the same data, but check CCP's
developer terms before relying on more of it.

## Format

JSON objects with one row per line, so that updates diff well. Each starts
with `source`: the SDE URL, `release` and `buildNumber`.

`universe.json`, read by `src/eve_data/universe.rs`:

- `scale`: what `position2D` was divided by (1e13)
- `regions`: `[regionID, name]`
- `systems`: `[solarSystemID, name, regionID, constellationID,
  securityStatus, map, position]`, sorted by ID. `map` is `[x, y]`,
  `position2D` divided by `scale` and rounded, with y negated so it
  points down as on screen; `null` outside known space. `position` is
  `[x, y, z]` in light years
- `gates`: `[solarSystemID, solarSystemID]`, each pair once, smaller ID
  first
- `stations`: `[stationID, solarSystemID, name]` of the NPC stations. Their
  names aren't in the SDE: the script asks ESI for them, at
  `/universe/names`, which is public

`types.json`, read by `src/eve_data/types.rs`:

- `categories`: `[categoryID, name]`
- `groups`: `[groupID, name, categoryID]`
- `types`: `[typeID, name, groupID, volume]`, in m³, then the volume when
  packaged if it's another, and the mass in kg for ships. Skins and the
  like are left out
- `ship_names`: `[name, typeID]`, the ships' names in the game's other
  languages: players link ships in their own
- `unnamed`: `[typeID, groupID]` of what isn't published but shows on a
  d-scan (wrecks, beacons, NPCs)
- `npcs`: the names of all NPCs, to tell a rat from a player in the game
  log
- `mining_holds`: `[typeID, least, most]`, how many m³ of ore a ship's mining
  hold takes, without skills and with all of them at 5. No module or rig
  changes it

`sites.json`, read by `src/eve_data/sites.rs`:

- `sites`: `[kind, name, names]`, the kind `ore` or `ice` and the names in
  the game's other languages; the prospecting arrays of sovereignty hubs
  are among them, from `types`. Gas sites aren't in the SDE. CCP's own
  leftovers are left out by name (`UNUSED` in the script): look at what
  the report says was added for new ones

`overview.json`, read by `src/eve_data/overview.rs`:

- `categories`: `[categoryID, name]`
- `groups`: `[groupID, name, categoryID]`, what a filter of the overview
  can show. The SDE doesn't say that: they're the groups of whole
  categories, but for a few that EVE leaves out (`NOT_LISTED` in the
  script) and a few of others (`ALSO_LISTED`)
- `whole`: the IDs of those whole categories: a new group of one is taken
  as listed
- `not_listed`: the IDs of the others in these categories
- `npc`: `[name, [groupID]]`, the six rows of EVE's own list, under "NPC",
  that each stand for several groups (`NPC` in the script)
- `unseen`: the IDs of groups that EVE's list doesn't show but filters have
  (`UNSEEN` in the script): most have nothing in them
- `types`: `[groupID, count, names]`, how many types a group has and the
  names of its first three, as EVE describes types but not groups. Those
  that aren't published count only where nothing else is in the group, as
  with NPCs, and CCP's own leftovers never do (`LEFT_OVER` in the script:
  look at the names after an update)

No file of CCP's says what's in `npc` and `unseen`. They were found on
2026-12-26 by comparing EVE's own list, on pictures of it, with the groups:

- Of the Entity groups 157 aren't among the 275 that EVE's list has there.
  Eight of those 275 were between two pictures, but the count fits.
- 144 of the 157 are ticked and unticked together, in two blocks, in the 90
  different filters looked at: the 126 of "Pirate NPC" and the 18 of
  "Mission NPC". That's very likely right, also where a name says otherwise:
  the missions' carriers go with the pirates.
- Seven more, the Ghost Sites' and Asteroid Rogue Drone Officer, are only in
  filters that have the pirates too, but not in the five that are likely
  older. They're taken as EVE's later additions to "Pirate NPC": likely.
- Concord Drone, Customs Official, Police Drone and Faction Drone are the
  only ones their rows can mean, by their names.
- Temporary Cloud and Zombie Entities go with none of the rows: `unseen`.

To be sure of a row, tick only that one in a new filter in EVE, save it, close
the client and look at which groups the filter has.

`words.txt` isn't CCP's: common English words, from the English Speller
Database, with its notice at the top, which must stay. It doesn't follow
EVE's patches.

## Updating

When CCP publishes a new SDE (after most patches), from the repository
root:

1. `python3 scripts/eve-data.py`

   It needs Python 3 and nothing else. It downloads the tables
   (about 160 MB), rewrites the four files, and prints the release and what
   changed against the previous file: systems added, removed, renamed,
   moved to another region or constellation, or moved on the map, and
   gates added or removed, and the same for ships and places to mine. With `--from DIR` it reads
   `<table>.jsonl` files from `DIR` instead, but then can't record the
   release, which the tests require: use it only to try things out.

2. Read the report. Expect small changes (a renamed system, a new
   gate). Hundreds of systems gone or moved usually means the export's
   format changed: check the tables' schemas
   (`<table>.schema.json` next to each table) against the field list
   above and fix the script before going further.

3. `cargo test eve_data`

   The tests in `src/eve_data/` check that the file parses, that it
   still covers known space (counts), that every system's region and
   every gate's ends exist, that IDs, names and positions are unique,
   and that a few landmarks hold (Jita in The Forge, the Jita–Perimeter
   gate, HED-GP in Catch, short gates inside a region). If CCP really
   renamed or moved a landmark, update the test and say so in the
   commit.

4. Commit only the four files in `assets/eve/` (and the script or tests, if they
   had to change, in their own commits), as
   `fix: update EVE's game data to SDE <release>`, with the script's
   report in the body. `fix` makes the next release carry it in its
   notes.
