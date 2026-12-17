#!/usr/bin/env python3
"""Build assets/map/sde.json, the region map's data, from CCP's SDE.

Downloads mapRegions, mapSolarSystems and mapStargates from the latest
SDE release (https://sde.evetech.net/), keeps the systems that have a
`position2D` (known space) and the gates between them, writes one
compact JSON file, and prints what changed against the file it
replaces. See docs/map-data.md for the format and how to update.

Usage:
    python3 scripts/map-data.py            # latest release
    python3 scripts/map-data.py --from DIR # <table>.jsonl files already
                                           # downloaded into DIR
Only the Python standard library is needed.
"""

import argparse
import gzip
import json
import sys
import urllib.request
from pathlib import Path

SDE = "https://sde.evetech.net/tranquility/latest/"
TABLES = ("mapRegions", "mapSolarSystems", "mapStargates")
OUT = Path(__file__).resolve().parent.parent / "assets" / "map" / "sde.json"
# position2D is in metres (about 1e17 across New Eden). Divided by this,
# it fits in integers of a few thousand, which keeps the file small and
# still separates every system.
SCALE = 1e13


def fetch(url):
    request = urllib.request.Request(
        url, headers={"Accept-Encoding": "gzip", "User-Agent": "dopamisk-map-data"}
    )
    with urllib.request.urlopen(request, timeout=120) as response:
        body = response.read()
        if response.headers.get("Content-Encoding") == "gzip":
            body = gzip.decompress(body)
        return body.decode("utf-8")


def rows(text):
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def load(source_dir):
    """The three tables, and where they came from."""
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


def build(tables, source):
    systems = [
        s for s in tables["mapSolarSystems"] if s.get("position2D") is not None
    ]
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
        #  x, y]: position2D / scale, y pointing down (screen axes).
        "systems": sorted(
            [
                s["solarSystemID"],
                s["name"]["en"],
                s["regionID"],
                s["constellationID"],
                round(s["securityStatus"], 4),
                round(s["position2D"]["x"] / SCALE),
                round(-s["position2D"]["y"] / SCALE),
            ]
            for s in systems
        ),
        # [solarSystemID, solarSystemID], each pair once, smaller ID first.
        "gates": [list(g) for g in gates if g[0] in ids and g[1] in ids],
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
        i for i in after.keys() & before.keys() if after[i][5:7] != before[i][5:7]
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


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--from", dest="source_dir", type=Path)
    args = parser.parse_args()
    old = json.loads(OUT.read_text("utf-8")) if OUT.exists() else None
    new = build(*load(args.source_dir))
    report(old, new)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        # One system or gate per line: diffs stay readable.
        f.write("{\n")
        f.write(f'"source": {json.dumps(new["source"])},\n')
        f.write(f'"scale": {json.dumps(new["scale"])},\n')
        for key in ("regions", "systems", "gates"):
            items = ",\n".join(json.dumps(x, ensure_ascii=False, separators=(",", ":")) for x in new[key])
            f.write(f'"{key}": [\n{items}\n]' + (",\n" if key != "gates" else "\n"))
        f.write("}\n")
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
