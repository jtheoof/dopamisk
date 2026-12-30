"""What the made-up EVE has told the made-up characters, for the picture of
the Notifications window. Best taken in the afternoon by EVE time: what's
some hours old is under Today then.
"""

import json
import time

NOW = int(time.time())
HOUR = 3600
DAY = 24 * HOUR
SYSTEMS = {s[1]: s[0] for s in json.load(open("/seed/universe.json"))["systems"]}
ANA, BRAM, CLEO, MIRA = "90000001", "90000002", "90000003", "90000004"
ALL = [ANA, BRAM, CLEO, MIRA]
ASTRAHUS, FORTIZAR, ATHANOR = 35832, 35833, 35835
NAMES = {
    "faction": {500019: "Sansha's Nation"},
    "corporation": {
        1000161: "True Creations",
        98000001: "Example Corp",
        98000002: "Example Raiders",
        98000003: "Sample Holdings",
        98000004: "Mockup Freight",
    },
    "character": {
        90000001: "Ana Prime",
        90000002: "Bram Testpilot",
        90000003: "Cleo Sample",
        90000004: "Mira Testpilot",
        90000101: "Rook Mockup",
        90000103: "Odo Example",
        90000201: "Scout Example",
        90000301: "Tess Mockup",
        90000302: "Jorin Sample",
    },
}


def ticks(t):
    return (t + 11644473600) * 10000000


def structure(kind, system, number, name):
    where = SYSTEMS[system]
    return (
        f"solarsystemID: {where}\nsolarSystemID: {where}\n"
        f"structureID: {1000000000000 + number}\nstructureTypeID: {kind}\n"
        f"structureName: {name}\n"
    )


HAVEN = structure(ASTRAHUS, "HED-GP", 11, "Example Haven")
DRILL = structure(ATHANOR, "GE-8JV", 12, "Example Drill")
FORT = structure(FORTIZAR, "SV5-8N", 2, "Mockup Fortizar")
HANDED = "charID: 90000103\noldOwnerCorpID: 98000002\nnewOwnerCorpID: "


def attacked(what, shield):
    return what + (
        "charID: 90000101\ncorpName: Example Raiders\n"
        "corpLinkData:\n- showinfo\n- 2\n- 98000002\n"
        f"shieldPercentage: {shield}\narmorPercentage: 100.0\nhullPercentage: 100.0\n"
    )


# How long ago, what EVE calls it, its text, whom it told and who sent it.
TOLD = [
    (25 * 60, "StructureUnderAttack", attacked(FORT, 71.4), [ANA, BRAM], 0),
    (40 * 60, "StructureLostShields", HAVEN + f"timestamp: {ticks(NOW + 28 * HOUR + 300)}\n", ALL, 0),
    (52 * 60, "StructureUnderAttack", attacked(HAVEN, 12.0), ALL, 0),
    (
        70 * 60,
        "MoonminingExtractionFinished",
        DRILL
        + f"autoTime: {ticks(NOW + 2 * HOUR + 720)}\n"
        + "oreVolumeByType:\n  45491: 120000.0\n  45492: 310000.0\n",
        ALL,
        0,
    ),
    (3 * HOUR, "CorpAppNewMsg", "applicationText: Hello!\ncharID: 90000201\ncorpID: 98000001\n", [ANA], 0),
    (DAY + 600, "StructureFuelAlert", HAVEN + "listOfTypesAndQty:\n- - 30\n  - 4246\n", ALL, 0),
    (DAY + 5000, "WarDeclared", "againstID: 98000001\ndeclaredByID: 98000002\ndelayHours: 24\n", ALL, 0),
    (2 * DAY, "InsurancePayoutMsg", "amount: 12500000.0\n", [MIRA], 0),
]
for n in range(17):
    to = [CLEO] if n % 3 else [CLEO, MIRA]
    TOLD.append((2 * HOUR + n * 21000, "NPCStandingsLost", "- [5, 6, -0.0021]\n", to, 500019))
for n in range(4):
    TOLD.append((2 * HOUR + 600 + n * 1500, "NPCStandingsLost", "- [5, 6, -0.0035]\n", [CLEO], 1000161))
for n, system in enumerate(["HED-GP", "GE-8JV", "SV5-8N", "HED-GP", "GE-8JV"]):
    drill = structure(ATHANOR, system, 100 + n, "Example Drill " + "ABCDE"[n])
    TOLD.append((20 * 60 + n * 40, "OwnershipTransferred", drill + HANDED + "98000001\n", ALL, 0))
for n, system in enumerate(["SV5-8N", "HED-GP", "GE-8JV"]):
    haven = structure(ASTRAHUS, system, 200 + n, "Mockup Haven " + "ABC"[n])
    TOLD.append((140 * 60 + n * 50, "OwnershipTransferred", haven + HANDED + "98000003\n", ALL, 0))


def told(character):
    """EVE's answer for one of them."""
    return [
        dict(
            notification_id=1000 + n * 10 + int(character[-1]),
            sender_id=sender,
            sender_type="faction",
            text=text,
            timestamp=time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(NOW - ago)),
            type=kind,
        )
        for n, (ago, kind, text, to, sender) in enumerate(TOLD)
        if character in to
    ]


def names(ids):
    """EVE's answer to whose these IDs are."""
    return [
        dict(category=category, id=i, name=of[i])
        for category, of in NAMES.items()
        for i in ids
        if i in of
    ]
