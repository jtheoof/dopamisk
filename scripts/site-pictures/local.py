"""A Local full of made-up pilots, for the picture of the Intel Scanner: who they are, as EVE tells it, and what zKillboard would have answered, which Dopamisk remembers.

Usage: local.py HOME, to write the list to copy and what's remembered.
"""

import json
import pathlib
import sys
import time

ALLIANCES = {99000401: ("Hollow Tide", "HTIDE"), 99000402: ("Lantern Pact", "LANTN")}
CORPORATIONS = {
    98000401: ("Hollow Tide Works", "HTW", 99000401),
    98000402: ("Dusty Moon Salvage", "DMS", 99000401),
    98000403: ("Ninth Lantern Co", "NLC", 99000402),
    98000404: ("Gravel and Rust", "GRB", 99000402),
    98000405: ("Wry Foxes", "WRY", None),
    98000406: ("Old Kettle Mining", "OLDK", None),
}
LOKI, SABRE, ISHTAR, GUARDIAN, TENGU = 29990, 22456, 12005, 11987, 29984
STILETTO, DRAKE, GILA, HERON, APOCALYPSE = 11198, 24698, 17715, 605, 642


def tag(what, count=0, level=None):
    return dict(tag=what, count=count, level=level)


# Name, corporation, danger, gang, its size, kills, losses, years, tags, ships
# (each with how many kills and losses).
PILOTS = [
    ("Brakka Prime", 98000401, 91, 96, 14, 2310, 188, 9, [tag("Cyno", 4), tag("BlackOps", 12)], [(TENGU, 88, 2), (LOKI, 61, 1), (SABRE, 20, 6)]),
    ("Dorn Prime", 98000401, 84, 99, 41, 4127, 402, 14, [tag("FleetCommander", 0, "High"), tag("Logistics", 6)], [(LOKI, 211, 3), (GUARDIAN, 95, 1), (ISHTAR, 67, 4), (SABRE, 29, 9), (STILETTO, 10, 2)]),
    ("Ilsa Prime", 98000402, 77, 93, 18, 968, 171, 7, [tag("Cyno", 2)], [(STILETTO, 40, 8), (SABRE, 33, 7)]),
    ("Marek Prime", 98000402, 72, 95, 22, 1204, 356, 5, [], [(ISHTAR, 71, 5), (DRAKE, 14, 3), (LOKI, 9, 0)]),
    ("Oona Prime", 98000401, 66, 99, 37, 1811, 94, 11, [tag("Logistics", 31)], [(GUARDIAN, 150, 4), (LOKI, 12, 0)]),
    ("Pell Prime", 98000401, 63, 97, 29, 742, 118, 4, [], [(ISHTAR, 52, 2), (SABRE, 18, 5), (STILETTO, 7, 1), (GILA, 3, 0)]),
    ("Quill Prime", 98000403, 69, 71, 8, 533, 204, 8, [tag("Bait", 12, "Medium")], [(DRAKE, 30, 12), (GILA, 21, 2)]),
    ("Rook Prime", 98000403, 61, 64, 6, 418, 163, 6, [tag("Ganker", 17)], [(STILETTO, 22, 9), (SABRE, 17, 4)]),
    ("Sable Prime", 98000404, 58, 82, 11, 290, 131, 3, [], [(APOCALYPSE, 19, 2), (DRAKE, 11, 5)]),
    ("Tove Prime", 98000404, 52, 88, 12, 311, 240, 10, [], [(LOKI, 16, 2), (ISHTAR, 14, 6), (HERON, 2, 7)]),
    ("Ulf Prime", 98000405, 55, 40, 4, 127, 61, 12, [tag("Cyno", 1)], [(GILA, 25, 3), (TENGU, 9, 1), (HERON, 4, 4)]),
    ("Vesna Prime", 98000405, 49, 52, 5, 88, 72, 2, [], [(SABRE, 13, 5), (STILETTO, 9, 4)]),
    ("Wick Prime", 98000405, 31, 75, 3, 12, 19, 0.7, [], [(DRAKE, 4, 3)]),
    ("Yara Prime", 98000406, 8, 100, 9, 2, 23, 1.1, [], [(HERON, 0, 6)]),
    ("Zeb Prime", 98000406, 0, None, None, 0, 4, 0.2, [tag("Rookie")], [(HERON, 0, 3), (DRAKE, 0, 1)]),
]
IDS = {pilot[0]: 90000401 + n for n, pilot in enumerate(PILOTS)}
CORPORATION = {IDS[pilot[0]]: pilot[1] for pilot in PILOTS}
# Of Ana Prime: EVE's standings, -10 to 10.
CONTACTS = {99000401: -10.0, 99000402: -5.0}


def split(all_of_it, shares):
    parts = [int(all_of_it * share / sum(shares)) for share in shares]
    parts[-1] += all_of_it - sum(parts)
    return parts


def stats(pilot, n):
    _, _, danger, gang, size, kills, losses, _, tags, ships = pilot
    alone = round(kills * (100 - (gang or 100)) / 100)
    many = (size or 1) / 45
    groups = split(kills - alone, (1 - many, 0.6, 0.3 + many * 4))
    space = zip(("Highsec", "Lowsec", "Nullsec", "Wormholes"), split(kills, (1 + n % 3 * n, 14 - n / 2, 85 - n * 5, 2 + n % 4 * 3)))
    flown = [dict(type_id=ship, kills=k, losses=lost) for ship, k, lost in ships]
    cynos = sum(t["count"] for t in tags if t["tag"] == "Cyno")
    others = [i for i, corporation in CORPORATION.items() if CORPORATIONS[corporation][2] and CORPORATIONS[corporation][2] == CORPORATIONS[pilot[1]][2]]
    return dict(
        danger=danger,
        gang=gang,
        gang_size=size,
        kills=kills,
        losses=losses,
        solo=alone,
        cynos=dict(all=cynos, standard=cynos, covert=0, industrial=0),
        fleet_commander=100 if tags and tags[0]["tag"] == "FleetCommander" else 0,
        tags=tags,
        group_sizes=[alone, *groups],
        space=sorted(([s, k] for s, k in space if k > 0), key=lambda s: -s[1]),
        recent_ships=flown,
        top_ships=flown[::-1],
        associates=others,
    )


def get(path):
    """EVE's answer, if it's one of these that's asked for."""
    match path[-3:]:
        case [*_, "corporations", which] if int(which) in CORPORATIONS:
            name, ticker, _ = CORPORATIONS[int(which)]
            return dict(name=name, ticker=ticker)
        case [*_, "alliances", which] if int(which) in ALLIANCES:
            name, ticker = ALLIANCES[int(which)]
            return dict(name=name, ticker=ticker)
        case ["characters", "90000001", "contacts"]:
            return [dict(contact_id=i, contact_type="alliance", standing=s) for i, s in CONTACTS.items()]
    return None


def post(path, asked):
    if path.endswith("universe/ids"):
        return dict(characters=[dict(id=IDS[name], name=name) for name in asked if name in IDS])
    if path.endswith("characters/affiliation"):
        # The player's own are in one that's nobody's contact.
        of = lambda i: CORPORATION.get(i, 98000499)
        return [dict(character_id=i, corporation_id=of(i)) | ({"alliance_id": a} if (a := CORPORATIONS.get(of(i), (0, 0, None))[2]) else {}) for i in asked]
    if path.endswith("universe/names"):
        named = {i: ("corporation", c[0]) for i, c in CORPORATIONS.items()} | {i: ("alliance", a[0]) for i, a in ALLIANCES.items()}
        named[98000499] = ("corporation", "Example Corporation")
        return [dict(category=named[i][0], id=i, name=named[i][1]) for i in asked if i in named]
    return None


if __name__ == "__main__":
    home, now = pathlib.Path(sys.argv[1]), int(time.time())
    own = ["Ana Prime", "Bram Testpilot", "Cleo Sample"]
    (home / "local.txt").write_text("\r\n".join([*own, *IDS]))
    known = {
        IDS[pilot[0]]: dict(sheet=[now, now - int(pilot[7] * 365.25 * 86400) - 86400, 0.5], stats=[now, stats(pilot, n)])
        for n, pilot in enumerate(PILOTS)
    }
    (home / ".cache/dopamisk/scanner.json").write_text(json.dumps(known))
