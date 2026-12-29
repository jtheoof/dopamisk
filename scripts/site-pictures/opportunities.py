"""What the made-up EVE says of its corporations' projects, for the pictures of
the Opportunities window. All of it is written for them: no project, name or
number is a real one, nor a changed one.

Usage: opportunities.py PICTURES, to draw the corporations' logos there.
"""

import json
import re
import sys
import time

NOW = int(time.time())
DAY = 24 * 3600
ANA, BRAM, CLEO, MIRA = 90000001, 90000002, 90000003, 90000004
EXAMPLE, SAMPLE = 98000001, 98000002
NAMES = {EXAMPLE: "Example Corp", SAMPLE: "Sample Holdings"}
IS_IN = {ANA: EXAMPLE, BRAM: EXAMPLE, CLEO: EXAMPLE, MIRA: SAMPLE}
FORTIZAR = 1000000000002
HED_GP, SV5_8N, GE_8JV, V_3YG7 = 30001161, 30001158, 30001198, 30001162
JITA_4_4 = 60003760


def date(t):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t))


def project(corporation, name, career, task, progress, **more):
    """`pays`: what's left of the ISK, and for each. `limit`: of a character."""
    left, each = more.get("pays", (None, None))
    listed = {
        "name": name,
        "state": "Active",
        "last_modified": date(NOW - DAY),
        "progress": dict(zip(("current", "desired"), progress)),
    }
    terms = {}
    if left:
        listed["reward"] = {"initial": left * 2.0, "remaining": float(left)}
        terms["reward_per_contribution"] = each
    if "limit" in more:
        terms["participation_limit"] = more["limit"]
    details = {
        "career": career,
        "created": date(NOW - 3 * DAY),
        "description": more.get("text", ""),
    }
    if "days" in more:
        details["expires"] = date(NOW + int(more["days"] * DAY))
    return corporation, listed, terms, details, task, more.get("gave", {})


def systems(*ids):
    return [{"solar_system_id": i} for i in ids]


ALL = [
    project(
        EXAMPLE,
        "Salvage for the Rig Shop",
        "Explorer",
        {"salvage_wreck": {"locations": systems(V_3YG7)}},
        (137, 900),
        pays=(26705000, 35000),
        limit=150,
        gave={ANA: 48, BRAM: 9},
        days=1.3,
        text="Leave no wreck behind in V-3YG7. The shop makes rigs of what you bring back.",
    ),
    project(
        EXAMPLE,
        "Ore for the New Refinery",
        "Industrialist",
        {"mine_material": {"locations": systems(HED_GP), "materials": [{"type_id": 81900}]}},
        (1200000, 5000000),
        pays=(310500000, 85.5),
        gave={CLEO: 350000},
    ),
    project(
        EXAMPLE,
        "Keep the Pipe Clean",
        "Enforcer",
        {"destroy_npc": {"locations": systems(GE_8JV)}},
        (810, 1000),
        pays=(12400000, 65000),
        limit=200,
    ),
    project(
        EXAMPLE,
        "Fuel for the Astrahus",
        "Industrialist",
        {
            "deliver_item": {
                "docking_locations": [{"structure_id": FORTIZAR}],
                "items": [{"group_id": 1136}],
            }
        },
        (700, 10000),
    ),
    project(
        SAMPLE,
        "Fleet Logistics",
        "Soldier of Fortune",
        {"remote_boost_shield": {"identities": [{"corporation_id": SAMPLE}]}},
        (350000, 1000000),
        pays=(75000000, 115),
        limit=50000,
        gave={MIRA: 50000},
    ),
    project(
        SAMPLE,
        "Nanite Paste Reserve",
        "Industrialist",
        {
            "manufacture_item": {
                "docking_locations": [{"station_id": JITA_4_4}],
                "items": [{"type_id": 28668}],
            }
        },
        (5000, 10000),
        pays=(22000000, 4400),
    ),
]
for number, (_, listed, *_) in enumerate(ALL):
    listed["id"] = f"00000000-0000-4000-8000-{number:012}"
CURSOR = {"before": "a", "after": "z"}


def get(path, who):
    """EVE's answer to the character `who`: a status and its body, or None if
    it isn't about projects."""
    if path.endswith(f"/universe/structures/{FORTIZAR}"):
        where = {"solar_system_id": SV5_8N, "owner_id": EXAMPLE, "type_id": 35833}
        return 200, {"name": "SV5-8N - Mockup Fortizar"} | where
    asked = re.search(r"/corporations/(\d+)/projects(?:/([\w-]+))?(/contribution/)?", path)
    if not asked:
        return None
    corporation = int(asked[1])
    if IS_IN.get(who) != corporation:
        return 403, {"error": "not yours"}
    own = [p for p in ALL if p[0] == corporation]
    if not asked[2]:
        # The first page has them all.
        first = "after=" not in path and "before=" not in path
        return 200, {"projects": [p[1] for p in own if first], "cursor": CURSOR}
    for _, listed, terms, details, task, gave in own:
        if listed["id"] == asked[2]:
            if asked[3]:
                return 200, {"contributed": gave.get(who, 0)}
            made = {"id": CLEO, "name": "Cleo Sample"}
            more = dict(creator=made, contribution=terms, details=details, configuration=task)
            return 200, listed | more
    return 404, {"error": "no such project"}


def post(path, body):
    """Who's in which corporation, and what those are called."""
    if path.endswith("/affiliation"):
        of = {"character_id": 0, "corporation_id": 1000125}
        return [of | {"character_id": i, "corporation_id": IS_IN.get(i, 1000125)} for i in json.loads(body)]
    if path.endswith("/names"):
        known = [i for i in json.loads(body) if i in NAMES]
        return [{"category": "corporation", "id": i, "name": NAMES[i]} for i in known]
    return None


def draw_logos(folder):
    from PIL import Image, ImageDraw

    def logo(corporation, ink, ground, shapes):
        picture = Image.new("RGBA", (512, 512))
        draw = ImageDraw.Draw(picture)
        draw.ellipse((8, 8, 504, 504), ground, ink, 28)
        for shape in shapes:
            draw.polygon(shape, ink)
        picture.resize((128, 128), Image.LANCZOS).save(f"{folder}/corporation-{corporation}", "PNG")

    roof = [(256, 125), (385, 325), (127, 325)]
    logo(EXAMPLE, "#7fb0c4", "#22343c", [roof, [(150, 350), (362, 350), (256, 405)]])
    bars = [(185, 128), (255, 85), (325, 43)]
    bars = [[(256 - w, y), (256 + w, y), (256 + w, y + 42), (256 - w, y + 42)] for y, w in bars]
    logo(SAMPLE, "#c98f5a", "#3a291c", bars)


if __name__ == "__main__":
    draw_logos(sys.argv[1])
