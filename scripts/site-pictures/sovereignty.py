"""Who holds the systems of null security, all made up, for the picture of
the map with Sovereignty: EVE's answers, and the alliances' drawn logos.
"""

import json
import pathlib

from PIL import Image, ImageDraw

ALLIANCES = {
    99000001: "Example Alliance",
    99000003: "Sample Coalition",
    99000008: "Placeholder Pact",
}


def get(path):
    """What EVE answers for who holds what. None: it's about something else."""
    if path[-2:] != ["sovereignty", "systems"]:
        return None
    systems = json.loads(pathlib.Path("/seed/universe.json").read_text())["systems"]
    ids = [*ALLIANCES]
    # A constellation has one holder, and some systems nobody.
    return {
        "solar_systems": [
            {
                "solar_system_id": system,
                "claim": {"alliance": {"alliance_id": ids[constellation % len(ids)]}},
            }
            for system, _, _, constellation, security, *_ in systems
            if security < 0 and system * 2654435761 % 2**32 // 2**7 % 9
        ]
    }


def names(ids):
    return [{"category": "alliance", "id": i, "name": ALLIANCES[i]} for i in ids if i in ALLIANCES]


def logos(folder):
    """A shield, a star and a moon, as large as the map asks for them."""
    shield = [(128, 14), (222, 50), (222, 128), (196, 190), (128, 244), (60, 190), (34, 128), (34, 50)]
    star = [(128, 10), (161, 92), (248, 98), (181, 154), (203, 240), (128, 193)]
    star += [(256 - x, y) for x, y in star[-2:0:-1]]
    for alliance in ALLIANCES:
        # Drawn larger, for smooth edges.
        picture = Image.new("RGBA", (1024, 1024))
        draw = ImageDraw.Draw(picture)

        def shape(points, ink):
            draw.polygon([(x * 4, y * 4) for x, y in points], fill=ink)

        if alliance == 99000001:
            shape(shield, "#3da877")
            shape([(128, 84), (182, 148), (128, 122), (74, 148)], "#f0f0f0")
        elif alliance == 99000003:
            shape(star, "#f0f0f4")
        else:
            draw.ellipse((56, 56, 968, 968), fill="#e2ad61")
            draw.ellipse((360, -40, 1160, 760), fill=(0, 0, 0, 0))
        for name, side in (("alliance", 64), ("alliance-large", 256)):
            picture.resize((side, side), Image.LANCZOS).save(folder / f"{name}-{alliance}", "PNG")
