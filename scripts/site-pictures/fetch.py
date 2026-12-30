"""EVE's public prices, item icons, and pictures of ships and structures, for the site's pictures.

Usage: fetch.py SEED. It asks for nothing that's about a player.
"""

import json
import pathlib
import sys
import time
import urllib.request

seed = pathlib.Path(sys.argv[1])
types = json.load(open(seed / "types.json"))["types"]
# All that have one of these in their name, and just these ships and structures.
ORES = ("Kylixium", "Mercoxit", "Jaspet", "Veldspar", "White Glaze", "Plagioclase", "Gneiss")
ITEMS = ("Hobgoblin II", "Hammerhead II", "Tritanium", "Pyerite", "Mexallon", "Isogen")
ITEMS += ("Megacyte", "Nocxium", "Zydrine")
ITEMS += ("Medium Shield Extender II", "Damage Control II", "Scourge Heavy Missile", "Nanite Repair Paste")
SHIPS = (
    "Apocalypse Charon Drake Gila Guardian Heron Hulk Ishtar Loki Mackinaw Orca "
    "Procurer Retriever Rorqual Sabre Skiff Stiletto Tengu"
).split()
STRUCTURES = ("Astrahus", "Fortizar", "Athanor")


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "dopamisk"})
    return urllib.request.urlopen(request, timeout=20).read()


(seed / "assets").mkdir(exist_ok=True)
(seed / "pictures").mkdir(exist_ok=True)
prices = seed / "assets/prices.json"
if not prices.exists():
    each = {}
    for price in json.loads(get("https://esi.evetech.net/latest/markets/prices/")):
        worth = price.get("average_price") or price.get("adjusted_price")
        if worth:
            each[str(price["type_id"])] = worth
    prices.write_text(json.dumps({"each": each, "until": int(time.time())}))
for number, name, *_ in types:
    ore = any(o in name for o in ORES) and "Blueprint" not in name and "Batch" not in name
    if not (ore or name in ITEMS + STRUCTURES or name in SHIPS):
        continue
    kinds = {"item": "icon?size=64"} | ({"render": "render?size=512"} if name in SHIPS else {})
    for kind, what in kinds.items():
        picture = seed / f"pictures/{kind}-{number}"
        if not picture.exists():
            picture.write_bytes(get(f"https://images.evetech.net/types/{number}/{what}"))
