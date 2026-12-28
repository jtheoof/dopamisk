#!/usr/bin/env python3
"""Build universe.json, types.json, sites.json and overview.json in assets/eve/
from CCP's SDE.

Downloads the tables it needs from the latest SDE release
(https://sde.evetech.net/), writes the systems, regions and gates to one
compact JSON file, the item types to another, the places to mine to a third
and the groups an overview lists to a fourth, and prints what changed against the files they replace. See docs/eve-data.md for the formats and
how to update.

Usage:
    python3 scripts/eve-data.py            # latest release
    python3 scripts/eve-data.py --from DIR # <table>.jsonl files already
                                           # downloaded into DIR
Only the Python standard library is needed.
"""

import argparse
import gzip
import json
import re
import sys
import urllib.request
from pathlib import Path

SDE = "https://sde.evetech.net/tranquility/latest/"
NAMES = "https://esi.evetech.net/latest/universe/names/"
TABLES = (
    "mapRegions",
    "mapSolarSystems",
    "mapStargates",
    "types",
    "groups",
    "categories",
    "dungeons",
    "npcStations",
    "typeDogma",
)
ASSETS = Path(__file__).resolve().parent.parent / "assets" / "eve"
OUT = ASSETS / "universe.json"
TYPES_OUT = ASSETS / "types.json"
SITES_OUT = ASSETS / "sites.json"
OVERVIEW_OUT = ASSETS / "overview.json"
# How much ore, ice and gas a ship's mining hold takes, in m3, and by how many
# percent each level of a skill makes it larger: of the dogma attributes
# generalMiningHoldCapacity and <skill>BonusGeneralMiningHoldCapacity (barges,
# exhumers, industrial command ships), and gallenteIndustrialBonusMiningHoldCapacity.
# Nothing that's fitted changes it.
MINING_HOLD = 1556
HOLD_SKILLS = (3187, 3198, 3212, 3241)
LEVELS = 5
# position2D is in metres (about 1e17 across New Eden). Divided by this,
# it fits in integers of a few thousand, which keeps the file small and
# still separates every system.
SCALE = 1e13
# Metres in a light year, as EVE counts jump range.
LIGHT_YEAR = 9.4607304725808e15
# Types by category. Those nobody names in chat, sees on a d-scan or looks
# for among their assets are left out, which keeps the file to a half.
SKIPPED = {"SKINs", "Personalization", "Special Edition Assets", "Expert Systems"}
# Not published, but on a d-scan: wrecks, beacons, NPCs, NPC stations.
ON_SCAN = {"Celestial", "Entity", "Station"}
# Archetypes of dungeons to mine in: ore anomalies, hidden belts, ice belts.
MINED = {27: "ore", 81: "ore", 28: "ice"}
# CCP's own leftovers among them, which no player sees.
UNUSED = re.compile(r"\bOLD$|^QA |^GREAD|Penalty|Prototype|Development|Tier2")

# The categories of what an overview lists, whole: Celestial, Station, Ship,
# Entity, Drone, Deployable, Starbase, Asteroid, Sovereignty Structures,
# Orbitals, Structure, Fighter.
OVERVIEW = (2, 3, 6, 11, 18, 22, 23, 25, 40, 46, 65, 87)
# The SDE doesn't say which of their groups EVE leaves out. These aren't in
# the filter of its own that shows all: regions, signatures, clouds, and
# structures that are long gone.
NOT_LISTED = {
    3, 4, 5, 11, 13, 16, 97, 227, 299, 305, 312, 364, 368, 382, 414, 418, 445,
    470, 480, 502, 519, 545, 710, 840, 877, 885, 903, 995, 1198, 1882, 1940,
    1971, 1973, 1975, 1980, 1983, 4055, 4430, 4579, 4714,
}
# Groups that are listed, of categories that aren't: bombs, probes, mercenary
# and capsuleer bases, and what homefront operations are about.
ALSO_LISTED = {90, 479, 492, 548, 863, 864, 1081, 1082, 1548, 4088, 4575}
# EVE's own list has these groups in six rows under "NPC", not each by itself.
# docs/eve-data.md says how it was found which is in which.
NPC = {
    "CONCORD NPC": [301],
    "Customs NPC": [446],
    "Faction Navy NPC": [288],
    "Mission NPC": [
        337, 520, 522, 523, 527, 533, 534, 816, 817, 818, 822, 823, 824, 825,
        826, 827, 828, 829,
    ],
    "Pirate NPC": [
        550, 551, 552, 553, 554, 555, 556, 557, 558, 559, 560, 561, 562, 563,
        564, 565, 566, 567, 568, 569, 570, 571, 572, 573, 574, 575, 576, 577,
        578, 579, 580, 581, 582, 583, 584, 593, 594, 595, 596, 597, 602, 603,
        604, 605, 606, 611, 612, 613, 614, 615, 620, 621, 622, 623, 624, 629,
        630, 631, 632, 633, 755, 756, 757, 758, 759, 760, 761, 789, 790, 791,
        792, 793, 794, 795, 796, 797, 798, 799, 800, 801, 802, 803, 804, 805,
        806, 807, 808, 809, 810, 811, 812, 813, 814, 819, 820, 821, 843, 844,
        845, 846, 847, 848, 849, 850, 851, 852, 861, 865, 866, 867, 868, 875,
        959, 960, 961, 982, 983, 984, 985, 986, 987, 1051, 1052, 1053, 1054,
        1056, 1174, 1252, 1255, 1259, 1262, 1265, 1288,
    ],
    "Police NPC": [182],
}
# Those a filter can have but EVE's own list doesn't show: most have nothing
# in them.
UNSEEN = [
    335, 492, 549, 920, 934, 1004, 1005, 1023, 1071, 1073, 1081, 1082, 1149,
    1165, 1274, 1297, 1312, 1405, 1407, 1409, 1410, 4575, 4828,
]
# Types to name of each group, to say what it is.
NAMED = 3
# CCP's own leftovers among those: "Wei Todaki_", "TEST Structure".
LEFT_OVER = re.compile(r"_|UNUSED|PLACEHOLDER|Do Not Translate|^(TEST|Test|testing) ")


def fetch(url):
    request = urllib.request.Request(
        url, headers={"Accept-Encoding": "gzip", "User-Agent": "dopamisk-eve-data"}
    )
    with urllib.request.urlopen(request, timeout=120) as response:
        body = response.read()
        if response.headers.get("Content-Encoding") == "gzip":
            body = gzip.decompress(body)
        return body.decode("utf-8")


def station_names(ids):
    """The names of NPC stations, which the SDE lacks: ESI has them, for anyone."""
    names = {}
    for start in range(0, len(ids), 1000):
        request = urllib.request.Request(
            NAMES,
            data=json.dumps(ids[start : start + 1000]).encode(),
            headers={"Content-Type": "application/json", "User-Agent": "dopamisk-eve-data"},
        )
        with urllib.request.urlopen(request, timeout=120) as response:
            names.update((n["id"], n["name"]) for n in json.load(response))
    missing = [i for i in ids if i not in names]
    if missing:
        sys.exit(f"ESI has no name for {len(missing)} stations, such as {missing[0]}")
    return names


def rows(text):
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def load(source_dir):
    """The tables, and where they came from."""
    if source_dir:
        tables = {t: rows((source_dir / f"{t}.jsonl").read_text("utf-8")) for t in TABLES}
        return tables, {"url": str(source_dir), "release": None, "buildNumber": None}
    index = json.loads(fetch(SDE))
    urls = {t["name"]: t["jsonl"]["url"] for t in index["tables"] if "jsonl" in t}
    tables = {}
    for t in TABLES:
        print(f"downloading {t}", file=sys.stderr)
        tables[t] = rows(fetch(urls.get(t) or f"{SDE}{t}.jsonl"))
    source = {
        "url": SDE,
        "release": index.get("release"),
        "buildNumber": index.get("buildNumber"),
    }
    return tables, source


def flat(position):
    if position is None:
        return None
    return [round(position["x"] / SCALE), round(-position["y"] / SCALE)]


def number(n):
    """Without the .0 of a whole one."""
    return int(n) if n == int(n) else n


def size(t, is_ship):
    """The volume in m3, then what it is when packaged if that's another,
    and the mass in kg for ships."""
    volume = number(t.get("volume", 0))
    packaged = number(t.get("packagedVolume", volume))
    if is_ship:
        return [volume, packaged, round(t.get("mass", 0))]
    return [volume] if packaged == volume else [volume, packaged]


def mining_hold(attributes):
    """What a mining hold takes without skills, and with all of them."""
    least = attributes[MINING_HOLD]
    most = least
    for skill in HOLD_SKILLS:
        most *= 1 + attributes.get(skill, 0) * LEVELS / 100
    return [number(least), number(round(most, 1))]


def build_types(tables, source):
    categories = {c["categoryID"]: c["name"]["en"] for c in tables["categories"]}
    groups = {g["groupID"]: g for g in tables["groups"]}
    category = lambda t: categories[groups[t["groupID"]]["categoryID"]]
    named = [t for t in tables["types"] if t.get("published") and category(t) not in SKIPPED]
    scanned = [t for t in tables["types"] if not t.get("published") and category(t) in ON_SCAN]
    dogma = {
        d["typeID"]: {a["attributeID"]: a["value"] for a in d.get("dogmaAttributes", [])}
        for d in tables["typeDogma"]
    }
    used = {t["groupID"] for t in named + scanned}
    used_categories = {groups[g]["categoryID"] for g in used}
    return {
        "source": source,
        # [categoryID, name]
        "categories": sorted([i, n] for i, n in categories.items() if i in used_categories),
        # [groupID, name, categoryID]
        "groups": sorted([i, groups[i]["name"]["en"], groups[i]["categoryID"]] for i in used),
        # [typeID, name, groupID, volume], the volume when packaged if it's
        # another, and the mass in kg for ships
        "types": sorted(
            [t["typeID"], t["name"]["en"], t["groupID"]]
            + size(t, category(t) == "Ship")
            for t in named
        ),
        # [name, typeID]: ships in EVE's other languages, where it differs
        "ship_names": sorted(
            {
                (name, t["typeID"])
                for t in named
                if category(t) == "Ship"
                for name in t["name"].values()
                if name != t["name"]["en"]
            }
        ),
        # [typeID, groupID]: a d-scan gives their name
        "unnamed": sorted([t["typeID"], t["groupID"]] for t in scanned),
        # The names of NPCs, to tell a rat from a player in the game log
        "npcs": sorted(
            {" ".join(t["name"].get("en", "").split()) for t in tables["types"] if category(t) == "Entity"}
            - {""}
        ),
        # [typeID, least, most]: ships' mining holds in m3, by the pilot's skills
        "mining_holds": sorted(
            [t["typeID"], *mining_hold(dogma[t["typeID"]])]
            for t in named
            if category(t) == "Ship" and dogma.get(t["typeID"], {}).get(MINING_HOLD)
        ),
    }


def build_sites(tables, source):
    # Several dungeons share a name: one of them is enough to know it by.
    sites = {}
    for d in sorted(tables["dungeons"], key=lambda d: d["dungeonID"]):
        kind = MINED.get(d.get("archetypeID"))
        name = " ".join(d.get("name", {}).get("en", "").split())
        if kind and name and not UNUSED.search(name):
            names = sites.setdefault((kind, name), set())
            names.update(" ".join(n.split()) for n in d["name"].values())
    # A sovereignty hub's upgrades that bring them, by their own names.
    for t in tables["types"]:
        name = t["name"]["en"]
        if t.get("published") and re.fullmatch(r"\w+ Prospecting Array \d", name):
            sites.setdefault(("ore", name), set()).update(t["name"].values())
    return {
        "source": source,
        # [kind, name, names in EVE's other languages]
        "sites": sorted([k, n, sorted(names - {n, ""})] for (k, n), names in sites.items()),
    }


def in_groups(types):
    """The names of what's in each group, by typeID. What isn't published only
    where nothing else is, as NPCs."""
    published, others = {}, {}
    for t in sorted(types, key=lambda t: t["typeID"]):
        name = " ".join(t["name"].get("en", "").split())
        if name and not LEFT_OVER.search(name):
            of = published if t.get("published") else others
            of.setdefault(t["groupID"], {})[name] = True
    return {group: list(names) for group, names in (others | published).items()}


def build_overview(tables, source):
    listed = lambda g: (
        g["groupID"] in ALSO_LISTED
        or (g["categoryID"] in OVERVIEW and g["groupID"] not in NOT_LISTED)
    )
    groups = [g for g in tables["groups"] if listed(g)]
    used = {g["categoryID"] for g in groups}
    types = in_groups(tables["types"])
    return {
        "source": source,
        # [categoryID, name]
        "categories": sorted(
            [c["categoryID"], c["name"]["en"]]
            for c in tables["categories"]
            if c["categoryID"] in used
        ),
        # Those whose new groups are listed too.
        "whole": list(OVERVIEW),
        # [groupID, name, categoryID]
        "groups": sorted([g["groupID"], g["name"]["en"], g["categoryID"]] for g in groups),
        # Groups of these categories that EVE's overview doesn't have.
        "not_listed": sorted(
            g["groupID"] for g in tables["groups"] if g["categoryID"] in used and not listed(g)
        ),
        # [name, [groupID]], the rows of EVE's list that are several groups
        "npc": [[name, ids] for name, ids in NPC.items()],
        # Listed only in a filter that has them.
        "unseen": UNSEEN,
        # [groupID, how many types are in it, the names of the first ones]
        "types": sorted(
            [g["groupID"], len(types[g["groupID"]]), types[g["groupID"]][:NAMED]]
            for g in groups
            if g["groupID"] in types
        ),
    }


def build(tables, source):
    names = station_names(sorted(s["stationID"] for s in tables["npcStations"]))
    systems = tables["mapSolarSystems"]
    ids = {s["solarSystemID"] for s in systems}
    used_regions = {s["regionID"] for s in systems}
    gates = sorted(
        {
            tuple(sorted((g["solarSystemID"], g["destination"]["solarSystemID"])))
            for g in tables["mapStargates"]
        }
    )
    return {
        "source": source,
        "scale": SCALE,
        # [regionID, name]
        "regions": sorted(
            [r["regionID"], r["name"]["en"]]
            for r in tables["mapRegions"]
            if r["regionID"] in used_regions
        ),
        # [solarSystemID, name, regionID, constellationID, securityStatus,
        #  map, position]: map is [x, y], position2D / scale with y
        #  pointing down (screen axes), null for systems not on the map;
        #  position is [x, y, z] in light years.
        "systems": sorted(
            [
                s["solarSystemID"],
                s["name"]["en"],
                s["regionID"],
                s["constellationID"],
                round(s["securityStatus"], 4),
                flat(s.get("position2D")),
                [round(s["position"][axis] / LIGHT_YEAR, 3) for axis in "xyz"],
            ]
            for s in systems
        ),
        # [solarSystemID, solarSystemID], each pair once, smaller ID first.
        "gates": [list(g) for g in gates if g[0] in ids and g[1] in ids],
        # [stationID, solarSystemID, name] of NPC stations.
        "stations": sorted(
            [s["stationID"], s["solarSystemID"], names[s["stationID"]]]
            for s in tables["npcStations"]
        ),
    }


def report(old, new):
    """Print what changed, for the commit message and the reviewer."""
    print(f"SDE release {new['source']['release']} (build {new['source']['buildNumber']})")
    if old is None:
        print(f"new file: {len(new['systems'])} systems, {len(new['gates'])} gates")
        return
    print(f"was release {old['source']['release']} (build {old['source']['buildNumber']})")
    before = {s[0]: s for s in old["systems"]}
    after = {s[0]: s for s in new["systems"]}
    added = sorted(after.keys() - before.keys())
    removed = sorted(before.keys() - after.keys())
    renamed = sorted(i for i in after.keys() & before.keys() if after[i][1] != before[i][1])
    moved = sorted(
        i for i in after.keys() & before.keys() if after[i][2:4] != before[i][2:4]
    )
    placed = sorted(
        i for i in after.keys() & before.keys() if after[i][5] != before[i][5]
    )
    old_gates = {tuple(g) for g in old["gates"]}
    new_gates = {tuple(g) for g in new["gates"]}
    name = lambda i: (after.get(i) or before.get(i))[1]
    print(f"systems: {len(before)} -> {len(after)}")
    for label, items in (
        ("added", added),
        ("removed", removed),
        ("renamed", renamed),
        ("moved to another region or constellation", moved),
        ("moved on the map", placed),
    ):
        if items:
            shown = ", ".join(name(i) for i in items[:20])
            more = f" and {len(items) - 20} more" if len(items) > 20 else ""
            print(f"  {label}: {len(items)} ({shown}{more})")
    for label, items in (
        ("gates added", new_gates - old_gates),
        ("gates removed", old_gates - new_gates),
    ):
        if items:
            shown = ", ".join(f"{name(a)}-{name(b)}" for a, b in sorted(items)[:20])
            print(f"{label}: {len(items)} ({shown})")
    if old["regions"] != new["regions"]:
        print("regions changed")
    print(f"stations: {len(old.get('stations', []))} -> {len(new['stations'])}")


def report_types(old, new):
    before = {t[0]: t for t in old["types"]} if old else {}
    after = {t[0]: t for t in new["types"]}
    print(f"types: {len(before)} -> {len(after)}")
    ships = {g[0] for g in new["groups"] if g[2] == 6}
    added = [after[i][1] for i in sorted(after.keys() - before.keys()) if after[i][2] in ships]
    removed = [before[i][1] for i in sorted(before.keys() - after.keys()) if before[i][2] in ships]
    for label, names in (("ships added", added), ("ships removed", removed)):
        if names:
            print(f"  {label}: {len(names)} ({', '.join(names[:20])})")


def report_sites(old, new):
    before = {s[1] for s in old["sites"]} if old else set()
    after = {s[1] for s in new["sites"]}
    print(f"places to mine: {len(before)} -> {len(after)}")
    for label, names in (("added", after - before), ("removed", before - after)):
        if names and old:
            print(f"  {label}: {len(names)} ({', '.join(sorted(names)[:20])})")


def report_overview(old, new):
    before = {g[0]: g[1] for g in old["groups"]} if old else {}
    after = {g[0]: g[1] for g in new["groups"]}
    print(f"groups on an overview: {len(before)} -> {len(after)}")
    for label, some, names in (
        ("added", after.keys() - before.keys(), after),
        ("removed", before.keys() - after.keys(), before),
    ):
        if some and old:
            print(f"  {label}: {len(some)} ({', '.join(sorted(names[i] for i in some)[:20])})")


def write(path, data):
    """One row per line: diffs stay readable."""
    path.parent.mkdir(parents=True, exist_ok=True)
    parts = []
    for key, value in data.items():
        if isinstance(value, list):
            rows = ",\n".join(
                json.dumps(x, ensure_ascii=False, separators=(",", ":")) for x in value
            )
            parts.append(f'"{key}": [\n{rows}\n]')
        else:
            parts.append(f'"{key}": {json.dumps(value)}')
    path.write_text("{\n" + ",\n".join(parts) + "\n}\n", encoding="utf-8", newline="\n")
    print(f"wrote {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--from", dest="source_dir", type=Path)
    args = parser.parse_args()
    read = lambda path: json.loads(path.read_text("utf-8")) if path.exists() else None
    tables, source = load(args.source_dir)
    for path, make, tell in (
        (OUT, build, report),
        (TYPES_OUT, build_types, report_types),
        (SITES_OUT, build_sites, report_sites),
        (OVERVIEW_OUT, build_overview, report_overview),
    ):
        new = make(tables, source)
        tell(read(path), new)
        write(path, new)


if __name__ == "__main__":
    main()
