# Map data

The region map (`dopamisk map`, built with `--features map`) draws New
Eden from `assets/map/sde.json`. That file is generated from CCP's
Static Data Export (SDE) by `scripts/map-data.py` and committed, so a
build needs no network. This page says where the data comes from and
how to update it after an EVE patch.

## Source

The SDE API: <https://sde.evetech.net/tranquility/latest/>, documented
at <https://developers.eveonline.com/docs/services/static-data/>.
`latest/` answers with the current release (`release`, `buildNumber`)
and the URL of each table. Three tables are used, as JSON Lines:

- `mapRegions`: `regionID`, `name.en`
- `mapSolarSystems`: `solarSystemID`, `name.en`, `regionID`,
  `constellationID`, `securityStatus`, `position2D`
- `mapStargates`: `solarSystemID`, `destination.solarSystemID`

`position2D` is CCP's schematic 2D layout of the map, the one the game
shows, not a projection of the 3D `position`. Only known space has
one: systems without it (wormholes and the like) are left out, along
with their gates. ESI has the same systems and gates but no
`position2D`, so it isn't used.

The SDE page states no licence of its own. CCP publishes the SDE for
third-party tools, and Rift ships the same data, but check CCP's
developer terms before the map leaves proof-of-concept status.

Rift (see `LICENSE.md`) gives the map's colours and how it loads EVE's
font, not its data.

## Format

One JSON object, with one system or gate per line so that updates
diff well:

- `source`: the SDE URL, `release` and `buildNumber` it was made from
- `scale`: what `position2D` was divided by (1e13)
- `regions`: `[regionID, name]`, only regions with systems
- `systems`: `[solarSystemID, name, regionID, constellationID,
  securityStatus, x, y]`, sorted by ID. `x` and `y` are `position2D`
  divided by `scale` and rounded, with y negated so it points down as
  on screen
- `gates`: `[solarSystemID, solarSystemID]`, each pair once, smaller ID
  first

`src/map/data.rs` reads it into `MapData`. It is embedded with
`include_str!`, so only `map` builds carry it.

## Updating

When CCP publishes a new SDE (after most patches), from the repository
root:

1. `python3 scripts/map-data.py`

   It needs Python 3 and nothing else. It downloads the three tables,
   rewrites `assets/map/sde.json`, and prints the release and what
   changed against the previous file: systems added, removed, renamed,
   moved to another region or constellation, or moved on the map, and
   gates added or removed. With `--from DIR` it reads
   `<table>.jsonl` files from `DIR` instead, but then can't record the
   release, which the tests require: use it only to try things out.

2. Read the report. Expect small changes (a renamed system, a new
   gate). Hundreds of systems gone or moved usually means the export's
   format changed: check the tables' schemas
   (`<table>.schema.json` next to each table) against the field list
   above and fix the script before going further.

3. `cargo test --features map map::data`

   The tests in `src/map/data.rs` check that the file parses, that it
   still covers known space (counts), that every system's region and
   every gate's ends exist, that IDs, names and positions are unique,
   and that a few landmarks hold (Jita in The Forge, the Jita–Perimeter
   gate, N2IS-B in Deklein, short gates inside a region). If CCP really
   renamed or moved a landmark, update the test and say so in the
   commit.

4. Commit only `assets/map/sde.json` (and the script or tests, if they
   had to change, in their own commits), as
   `fix(map): update map data to SDE <release>`, with the script's
   report in the body. `fix` makes the next release carry it in its
   notes.
