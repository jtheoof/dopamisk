"""A made-up EVE folder, config and cache for the site's pictures.

Every name in it is made up. The systems are the ones all examples use:
HED-GP and around it, Jita and Amarr. Usage: scene.py HOME CONFIG SEED THEME
"""

import datetime
import json
import pathlib
import random
import shutil
import struct
import sys
import time
import zlib

home = pathlib.Path(sys.argv[1])
cfg = pathlib.Path(sys.argv[2])
seed = pathlib.Path(sys.argv[3])
theme = {"soe": "Servant Sisters of EVE", "ore": "ORE", "gallente": "Gallente"}.get(sys.argv[4], "")
now = int(time.time())
random.seed(7)
BOM = chr(0xFEFF)
WHO = {
    "Ana Prime": 90000001,
    "Bram Testpilot": 90000002,
    "Cleo Sample": 90000003,
    "Mira Testpilot": 90000004,
}
ALTS = {"Dara Placeholder": 90000005, "Nia Sample": 90000006, "Oli Example": 90000007}
FOES = {
    "Rook Mockup": 90000101,
    "Vex Placeholder": 90000102,
    "Odo Example": 90000103,
    "Zia Notreal": 90000104,
}
SCOUTS = {"Scout Example": 90000201, "Watch Example": 90000202}
user = home / ".local/share/Steam/steamapps/compatdata/8500/pfx/drive_c/users/steamuser"
G = user / "Documents/EVE/logs/Gamelogs"
C = user / "Documents/EVE/logs/Chatlogs"
S = user / "AppData/Local/CCP/EVE/c_ccp_eve_tq_tranquility/settings_Default"
for d in (G, C, S, cfg):
    d.mkdir(parents=True, exist_ok=True)


def st(t):
    return datetime.datetime.fromtimestamp(t, datetime.timezone.utc)


def f1(t):
    return st(t).strftime("%Y.%m.%d %H:%M:%S")


def f2(t):
    return st(t).strftime("%Y%m%d_%H%M%S")


# --- game logs: an hour of mining
ores = {
    "Ana Prime": [("Kylixium II-Grade", 410)],
    "Bram Testpilot": [("Kylixium", 620)],
    "Cleo Sample": [("Kylixium III-Grade", 330), ("Jaspet III-Grade", 900)],
    "Mira Testpilot": [("Kylixium II-Grade", 150)],
}
start = now - 3900
for k, (n, i) in enumerate(WHO.items()):
    (S / f"core_char_{i}.dat").write_bytes(b"~\0\0\0\0\x16\0")
    L = ["-" * 60, "  Gamelog", f"  Listener: {n}", f"  Session Started: {f1(start)}", "-" * 60]
    t = start + 60 + k * 7
    j = 0
    while t < now - 20:
        o, u = ores[n][j % len(ores[n])]
        u = int(u * random.uniform(0.96, 1.04))
        L.append(
            f"[ {f1(t)} ] (mining) You mined <color=#ff8dc169>{u}</color> units of <color=#ffffffff>{o}</color>"
        )
        if j % 9 == 5:
            L.append(
                f"[ {f1(t + 1)} ] (mining) Critical mining success! You mined an additional <color=#fff6d265>{u * 2}</color> units of <color=#ffffffff>{o}</color>"
            )
        if j % 14 == 11 and t < now - 300:
            L.append(
                f"[ {f1(t + 20)} ] (notify) Successfully compressed {o} into {u * 12:,} Compressed {o}."
            )
        t += 95 + k * 11
        j += 1
    (G / f"{f2(start)}_{i}.txt").write_text("\r\n".join(L) + "\r\n")


# --- chat: where everyone is, and an intel channel
def chat(ch, who, lines):
    head = (
        BOM
        + "\n\n  ---------------\n\n  Channel Name:    %s\n  Listener:        %s\n  ---------------\n\n"
        % (ch, who)
    )
    body = "".join(BOM + "[ %s ] %s > %s\r\n" % (f1(t), a, x) for t, a, x in lines)
    (C / f"{ch}_{f2(start)}_{WHO[who]}.txt").write_bytes((head + body).encode("utf-16-le"))


intel = [
    (now - 1500, "Scout Example", "SV5-8N clr"),
    (now - 700, "Watch Example", "GE-8JV  Odo Example  (Heron)"),
    (now - 210, "Watch Example", "V-3YG7  gate camp  Vex Placeholder  Zia Notreal  Sabre  bubbles"),
    (now - 75, "Scout Example", "SV5-8N  Rook Mockup  (Loki)  +3"),
    (now - 32, "Scout Example", "SV5-8N  Rook Mockup  Vex Placeholder  Loki  Sabre  Sabre"),
]
# Hours ago, for the picture of them.
if sys.argv[4] == "wormholes":
    intel = [
        (now - 22200, "Scout Example", "F9E-KX wh"),
        (now - 9900, "Watch Example", "Keberz wh"),
        (now - 2500, "Scout Example", "D-GTMI  wh to nullsec"),
    ]
# Some jumps away, for the picture of the way there.
if sys.argv[4] == "rows":
    intel = [(now - 15, "Scout Example", "D-GTMI  Rook Mockup  Vex Placeholder  Loki  Sabre")]
for n in WHO:
    chat("Local", n, [(start + 5, "EVE System", "Channel changed to Local : HED-GP")])
    chat("example.intel", n, intel)
# --- config
(cfg / "config.toml").write_text("""display_width = 1920
display_height = 1080
panel_height = 0
eve_width = 1037
eve_height = 1080
characters = ["Ana Prime", "Bram Testpilot", "Cleo Sample", "Mira Testpilot", "Dara Placeholder", "Nia Sample", "Oli Example"]
preview_width = 288
preview_height = 186
show_previews = true
main_character = "Ana Prime"
enable_mouse_buttons = false
[intel]
[[intel.channels]]
name = "example.intel"
region = "Catch"
[map]
tab = "Catch"
legend = false
[alerts]
volume = 60
[[alerts.rules]]
popup = true
sound = "warning"
repeat_secs = 60
when = { what = "intel", of = ["pilots", "gate-camp"], near = { system = "HED-GP" }, to = 5 }
[[alerts.rules]]
popup = true
sound = "rise"
repeat_secs = 0
when = { what = "mining", of = ["nearly-full", "crystal-destroyed", "asteroid-depleted"] }
[alerts.rules.sounds]
crystal-destroyed = "crystal"
asteroid-depleted = false
[alerts.rules.volumes]
crystal-destroyed = 85
""")
# --- what EVE would have answered
c = home / ".cache/dopamisk"
c.mkdir(parents=True, exist_ok=True)
shutil.copytree(seed / "pictures", c / "pictures", dirs_exist_ok=True)
shutil.copytree(seed / "assets", c / "assets", dirs_exist_ok=True)
known = {
    n.lower(): {"pilot": {"id": i, "name": n, "activity": "Active"}, "asked": now}
    for d in (WHO, ALTS, FOES, SCOUTS)
    for n, i in d.items()
}
json.dump(known, open(c / "pilots.json", "w"))


# portraits: a drawn figure, nobody's
def png(path, rgb, n=64):
    rows = b""
    for y in range(n):
        rows += b"\0"
        for x in range(n):
            dx = (x - 31.5) / n
            dy = (y - 24) / n
            head = dx * dx + dy * dy < 0.034
            b = (dx / 0.36) ** 2 + ((y - 66) / n / 0.42) ** 2 < 1
            g = 1 - 0.35 * y / n
            q = [int(v * g * 0.35) for v in rgb]
            if head or b:
                q = [int(min(255, v * (1.0 if head else 0.72))) for v in rgb]
            rows += bytes(q)

    def ch(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))

    open(path, "wb").write(
        b"\x89PNG\r\n\x1a\n"
        + ch(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 2, 0, 0, 0))
        + ch(b"IDAT", zlib.compress(rows))
        + ch(b"IEND", b"")
    )


pal = [
    (136, 192, 208),
    (163, 190, 140),
    (235, 203, 139),
    (180, 142, 173),
    (208, 135, 112),
    (191, 97, 106),
    (129, 161, 193),
    (143, 188, 187),
    (200, 200, 200),
    (170, 150, 120),
]
for (n, i), p in zip([*WHO.items(), *FOES.items(), *SCOUTS.items()], pal):
    png(c / f"pictures/pilot-{i}", p)
# Whom they have contracts with, and who writes to them.
for i, p in ((90000301, pal[8]), (90000302, pal[7])):
    png(c / f"pictures/pilot-{i}", p)
png(c / "pictures/corporation-98000004", pal[6])
if sys.argv[4] in ("sovereignty", "timers"):
    sys.path.insert(0, str(pathlib.Path(__file__).parent))
    sys.dont_write_bytecode = True
    import sovereignty

    sovereignty.logos(c / "pictures")
    config = (cfg / "config.toml").read_text()
    config = config.replace("[map]\n", '[map]\ncolors = "sovereignty"\nansiblex_routes = false\n')
    if sys.argv[4] == "timers":
        config = config.replace("[map]\n", "[map]\ntimers_open = true\n")
    (cfg / "config.toml").write_text(config)
# A Large Kylixium Deposit: how much there is of each ore when it's full, in
# units, how much of that others left, and how much of it at the second scan.
site = [
    ("Kylixium", 4062500, 0.44, 0.42),
    ("Kylixium II-Grade", 2708333, 0.31, 0.3),
    ("Kylixium III-Grade", 1354166, 0.27, 0.27),
    ("Kylixium IV-Grade", 541667, 0, 0),
    ("Plagioclase", 1300000, 1, 1),
    ("Plagioclase II-Grade", 928571, 0.61, 0.58),
    ("Plagioclase III-Grade", 928571, 1, 1),
    ("Plagioclase IV-Grade", 928500, 0.37, 0.37),
    ("Gneiss", 65000, 0.72, 0.72),
    ("Gneiss II-Grade", 26000, 0.48, 0.48),
    ("Gneiss III-Grade", 26000, 0, 0),
    ("Gneiss IV-Grade", 25900, 0, 0),
    ("Jaspet", 65000, 0.83, 0.83),
    ("Jaspet II-Grade", 65000, 1, 1),
    ("Jaspet III-Grade", 64800, 0.55, 0.55),
    ("Jaspet IV-Grade", 32500, 0, 0),
]
volumes = {"Kylixium": 1.2, "Plagioclase": 0.35, "Gneiss": 5, "Jaspet": 2}


def survey(left):
    """Two rocks of each ore. The first one is as it was at every scan."""
    rows = []
    for k, (ore, full, *shares) in enumerate(site):
        first = int(full * shares[1] * 0.6)
        for units in (first, int(full * shares[left]) - first):
            m3 = int(units * volumes[ore.split()[0]])
            if units:
                rows.append(f"{ore}\t{units:,}\t{m3:,} m3\t-\t{8 + k} km")
    return "\r\n".join(rows)


(home / "survey.txt").write_text(survey(0))
(home / "survey2.txt").write_text(survey(1))
scan = [
    (29990, "Loki", "Loki", "14 km"),
    (22456, "Sabre", "Sabre", "21 km"),
    (22456, "Sabre", "Sabre", "22 km"),
    (12005, "Ishtar", "Ishtar", "1.2 AU"),
    (12005, "Ishtar", "Ishtar", "1.2 AU"),
    (11198, "Stiletto", "Stiletto", "8,120 m"),
    (605, "Heron", "Heron", "3.4 AU"),
    (24698, "Drake", "Drake", "3.4 AU"),
    (24698, "Drake", "Drake", "3.5 AU"),
    (29984, "Tengu", "Tengu", "3.4 AU"),
]
(home / "dscan.txt").write_text("\r\n".join("\t".join([str(i), n, t, d]) for i, n, t, d in scan))
(home / "probes.txt").write_text(
    "\r\n".join(
        [
            "KYL-204\tCosmic Anomaly\tOre Site\tLarge Kylixium Deposit\t100.0%\t2,140 km",
            "VEL-118\tCosmic Anomaly\tOre Site\tSmall Veldspar Deposit\t100.0%\t8.12 AU",
            "ICE-771\tCosmic Anomaly\tOre Site\tPristine White Glaze Belt\t100.0%\t14.4 AU",
            "MER-062\tCosmic Anomaly\tOre Site\tEnormous Mercoxit Deposit\t100.0%\t21.3 AU",
        ]
    )
)
# --- EVE's settings: overviews, in EVE's own format
S = next(home.rglob("settings_Default"))
c = home / ".cache/dopamisk"


def size(n):
    return bytes([n]) if n < 255 else b"\xff" + struct.pack("<I", n)


def R(b):
    return ("raw", b)


def enc(x):
    if isinstance(x, tuple) and x and x[0] == "raw":
        return x[1]
    if isinstance(x, str):
        b = x.encode()
        return b"\x2e" + size(len(b)) + b
    if isinstance(x, bool):
        return b"\x1f" if x else b"\x20"
    if isinstance(x, int):
        return b"\x04" + struct.pack("<i", x)
    if isinstance(x, float):
        return b"\x0a" + struct.pack("<d", x)
    if x is None:
        return b"\x01"
    if isinstance(x, list):
        return b"\x14" + size(len(x)) + b"".join(map(enc, x))
    if isinstance(x, D):
        return b"\x16" + size(len(x.p)) + b"".join(enc(v) + enc(k) for k, v in x.p)


class D:
    def __init__(s, *p):
        s.p = p


NAME = R(b"\x11" + bytes([52]))
FLAG = R(b"\x11" + bytes([29]))


def setting(v):
    return R(b"\x2c\x03" + struct.pack("<q", 133000000000000000) + enc(v))


def filt(groups, never=(), always=()):
    return D(
        ("filteredStates", list(never)),
        ("groups", list(groups)),
        ("alwaysShownStates", list(always)),
    )


ships = [
    25,
    26,
    27,
    28,
    324,
    358,
    380,
    419,
    420,
    463,
    541,
    543,
    830,
    831,
    832,
    833,
    834,
    893,
    894,
    898,
    900,
    906,
    963,
    1201,
    1202,
    1305,
    1527,
    1534,
]


def tab(n, color, f):
    return D((NAME, n), ("color", color), ("overview", f), ("bracket", "_BracketFilterShowAll"))


def overview(simple=False):
    tabs = [
        (0, tab("Combat", [1.0, 0.4, 0.4], "Threats")),
        (1, tab("Fleet", [0.4, 0.8, 1.0], "Friends")),
        (2, tab("Mining", [1.0, 0.85, 0.4], "Rocks")),
        (3, tab("Travel", [0.6, 1.0, 0.6], "Gates")),
        (4, tab("All", None, "Everything")),
    ]
    if simple:
        tabs = [tabs[0], tabs[4]]
    fl = [
        ("Threats", filt(ships, (11, 12, 14, 16))),
        ("Friends", filt(ships, (13, 18, 48, 50))),
        (
            "Rocks",
            filt([450, 451, 452, 453, 454, 455, 456, 457, 458, 459, 460, 461, 462, 465, 463, 543]),
        ),
        ("Gates", filt([10, 15, 1657])),
        ("Everything", filt(ships + [10, 15, 462, 1657])),
    ]
    looks = {
        11: (0.75, 0.35, 1.0),
        14: (0.1, 0.6, 0.1),
        12: (0.1, 0.6, 0.1),
        13: (1.0, 0.1, 0.1),
        18: (1.0, 0.35, 0.0),
        16: (0.2, 0.5, 1.0),
        50: (1.0, 0.8, 0.1),
        48: (0.6, 0.6, 0.6),
    }
    ord_ = [13, 50, 18, 11, 12, 14, 16, 48]
    col = [([FLAG, k], [*map(float, v), 1.0]) for k, v in looks.items()] + [
        (["background", k], [v[0] * 0.6, v[1] * 0.6, v[2] * 0.6, 1.0]) for k, v in looks.items()
    ]
    o = D(
        ("tabsettings_new", setting(D(*tabs))),
        ("tabsByWindowInstanceID", setting([[k for k, _ in tabs]])),
        ("overviewProfilePresets", setting(D(*fl))),
        ("activeOverviewPreset", setting("Everything")),
        ("flagOrder2", setting(ord_)),
        ("flagStates2", setting(ord_)),
        ("backgroundOrder2", setting(ord_)),
        ("backgroundStates2", setting([13, 18, 11] if not simple else [13])),
        ("stateColors", setting(D(*col))),
        ("stateBlinks", setting(D(([FLAG, 13], True)))),
        ("useSmallText", setting(0)),
    )
    return b"~\0\0\0\0" + enc(D(("ui", D()), ("overview", o)))


for a, s in ((9100001, False), (9100002, True), (9100003, True), (9100004, True)):
    (S / f"core_user_{a}.dat").write_bytes(overview(s))
if theme:
    open(cfg / "config.toml", "a").write('[window_theme]\nname = "%s"\n' % theme)
# assets
T = {n: i for i, n, *_ in json.load(open(seed / "types.json"))["types"]}
U = json.load(open(seed / "universe.json"))
sysid = {s[1]: s[0] for s in U["systems"]}
st = {s[2]: s[0] for s in U["stations"]}
jita = next(i for n, i in st.items() if n.startswith("Jita IV - Moon 4 - Caldari Navy"))
amarr = next(i for n, i in st.items() if n.startswith("Amarr VIII (Oris) - Emperor"))
keep = 1000000000001
fort = 1000000000002
A = home / ".cache/dopamisk/assets"
A.mkdir(parents=True, exist_ok=True, mode=0o700)
have = {
    "Ana Prime": [
        (
            keep,
            "item",
            [
                ("Orca", 1),
                ("Rorqual", 1),
                ("Compressed Kylixium", 412000),
                ("Compressed Jaspet", 38000),
            ],
        ),
        (
            jita,
            "station",
            [("Tritanium", 48000000), ("Compressed Kylixium", 1250000), ("Charon", 1)],
        ),
        (amarr, "station", [("Apocalypse", 1)]),
    ],
    "Bram Testpilot": [
        (keep, "item", [("Hulk", 1), ("Mackinaw", 1), ("Hobgoblin II", 40)]),
        (jita, "station", [("Drake", 2), ("Mexallon", 2600000)]),
    ],
    "Cleo Sample": [
        (keep, "item", [("Hulk", 1), ("Procurer", 2)]),
        (fort, "item", [("Sabre", 2), ("Loki", 1), ("Hammerhead II", 120)]),
    ],
    "Mira Testpilot": [
        (keep, "item", [("Skiff", 1), ("Pyerite", 9000000)]),
        (amarr, "station", [("Guardian", 1), ("Isogen", 800000)]),
    ],
}
n = 1100000000000
for who, i in WHO.items():
    items = []
    for at, kind, things in have[who]:
        for t, q in things:
            if t not in T:
                print("no type", t)
                continue
            n += 1
            items.append(
                dict(
                    item_id=n,
                    type_id=T[t],
                    quantity=q,
                    location_id=at,
                    location_type=kind,
                    location_flag="Hangar",
                    is_singleton=q == 1,
                    is_blueprint_copy=False,
                )
            )
    json.dump(
        dict(id=i, name=who, items=items, given={}, modified=now - 1200, until=now + 86400),
        open(A / f"{i}.json", "w"),
    )
json.dump(
    dict(
        structures={
            str(keep): dict(
                name="HED-GP - Example Refinery",
                solar_system_id=sysid["HED-GP"],
                type_id=35836,
                asked=now,
            ),
            str(fort): dict(
                name="SV5-8N - Mockup Fortizar",
                solar_system_id=sysid["SV5-8N"],
                type_id=35833,
                asked=now,
            ),
        },
        stations={
            str(jita): next(k for k, v in st.items() if v == jita),
            str(amarr): next(k for k, v in st.items() if v == amarr),
        },
        types={},
        closed={},
    ),
    open(A / "names.json", "w"),
)
P = json.load(open(A / "prices.json"))
P["until"] = now + 86400
json.dump(P, open(A / "prices.json", "w"))
sc = [
    "esi-location.read_location.v1",
    "esi-assets.read_assets.v1",
    "esi-universe.read_structures.v1",
    "esi-search.search_structures.v1",
    "esi-ui.write_waypoint.v1",
    "esi-characters.read_contacts.v1",
    "esi-corporations.read_contacts.v1",
    "esi-alliances.read_contacts.v1",
    "esi-characters.read_notifications.v1",
    "esi-contracts.read_character_contracts.v1",
    "esi-mail.read_mail.v1",
    "esi-clones.read_clones.v1",
    "esi-fleets.read_fleet.v1",
    "esi-location.read_ship_type.v1",
    "esi-corporations.read_projects.v1",
]
(home / "logins").mkdir()
for who, i in WHO.items():
    json.dump(
        dict(
            name=who,
            scopes=sc,
            client_id="f17f6d5478a74631bd26060f3a765e00",
            refresh_token=f"made-up-{i}",
        ),
        open(home / f"logins/{i}", "w"),
    )
# --- where home stations and jump clones are
K = c / "clones"
K.mkdir(mode=0o700, exist_ok=True)
homes = {
    "Ana Prime": (fort, [jita, amarr]),
    "Bram Testpilot": (fort, [jita]),
    "Cleo Sample": (keep, [amarr]),
    "Mira Testpilot": (keep, []),
}


def spot(i):
    return dict(location_id=i, location_type="structure" if i >= 10**12 else "station")


named = {
    str(keep): dict(structure=["HED-GP - Example Refinery", sysid["HED-GP"]], asked=now),
    str(fort): dict(structure=["SV5-8N - Mockup Fortizar", sysid["SV5-8N"]], asked=now),
}
for n, (home_at, jumps) in homes.items():
    json.dump(
        dict(
            id=WHO[n],
            name=n,
            home=spot(home_at),
            jump=[spot(j) for j in jumps],
            structures=named,
            asked=now,
        ),
        open(K / f"{WHO[n]}.json", "w"),
    )
# --- Ansiblexes, all of them made up: the file for those of every system
bridges = [
    ("SV5-8N", "MH9C-S"),
    ("HED-GP", "WLAR-J"),
    ("A-803L", "YHN-3K"),
    ("36N-HZ", "CX65-5"),
    ("8B-2YA", "K717-8"),
    ("V-3YG7", "WQH-4K"),
    ("JBY6-F", "KA6D-K"),
    ("G-7WUF", "I-8D0G"),
    ("9-8GBA", "R-K4QY"),
    ("UL-7I8", "G7AQ-7"),
]
ends = [end for a, b in bridges for end in ((a, b), (b, a))]
ana = WHO["Ana Prime"]
(c / "structures").mkdir(mode=0o700, exist_ok=True)
json.dump(
    dict(
        asked=now,
        until=now + 86400,
        by=[*WHO.values()],
        seen={
            str(1040000000001 + n): dict(
                name=f"{a} » {b}",
                kind=35841,
                system=sysid[a],
                who=[ana],
                closed=[],
                told=ana,
                asked=now,
            )
            for n, (a, b) in enumerate(ends)
        },
    ),
    open(c / "structures/0.json", "w"),
)
# --- how much each hold takes, as if it had been full once
(home / ".local/state/dopamisk").mkdir(parents=True)
json.dump(
    {
        "sizes": {
            "Ana Prime": {"22544": 15000},
            "Bram Testpilot": {"22548": 35000},
            "Cleo Sample": {"22548": 35000},
            "Mira Testpilot": {"17478": 27500},
        }
    },
    open(home / ".local/state/dopamisk/holds.json", "w"),
)
# --- alts, accounts and shortcuts
S = next(home.rglob("settings_Default"))
c = home / ".cache/dopamisk"
src = (S / "core_char_90000001.dat").read_bytes()
for i in ALTS.values():
    (S / f"core_char_{i}.dat").write_bytes(src)
for n, i in ALTS.items():
    (G / f"20261226_200000_{i}.txt").write_text(
        "-" * 60
        + f"\r\n  Gamelog\r\n  Listener: {n}\r\n  Session Started: 2026.12.26 20:00:00\r\n"
        + "-" * 60
        + "\r\n"
    )
pics = ["pilot-90000101", "pilot-90000103", "pilot-90000201"]
for i, p in zip(ALTS.values(), pics):
    (c / f"pictures/pilot-{i}").write_bytes((c / f"pictures/{p}").read_bytes())
acc = [
    (9100001, "Main", ["Ana Prime", "Dara Placeholder", "Nia Sample"]),
    (9100002, "Scout", ["Bram Testpilot", "Oli Example"]),
    (9100003, "Mining", ["Cleo Sample"]),
    (9100004, "Hauler", ["Mira Testpilot"]),
]
(cfg / "eve_accounts.toml").write_text(
    "".join(
        '[[account]]\nid = %d\nname = "%s"\ncharacters = %s\n' % (a, n, json.dumps(w))
        for a, n, w in acc
    )
)
t = (cfg / "config.toml").read_text()
t += "".join(
    '[character_hotkeys."%s"]\nvk = %d\n' % (n, 59 + k)
    for k, n in enumerate(["Ana Prime", "Bram Testpilot", "Cleo Sample", "Mira Testpilot"])
)
(cfg / "config.toml").write_text(t)
spots = {
    "Ana Prime": (366, 686),
    "Dara Placeholder": (366, 686),
    "Nia Sample": (366, 686),
    "Bram Testpilot": (666, 686),
    "Oli Example": (666, 686),
    "Cleo Sample": (966, 686),
    "Mira Testpilot": (1266, 686),
}
(cfg / "preview_positions.toml").write_text(
    "cycle_by_layout = true\n[positions]\n"
    + "".join('"%s" = [%d, %d]\n' % (n, *p) for n, p in spots.items())
)
