"""Cut and save what the box took: finish.py OUT IMG INTERFACE.

Preview Layout shows the previews on black. INTERFACE, the drawn game's own
windows, is added around them.

Nothing but the pixels is kept: no metadata.
"""

import pathlib
import sys

from PIL import Image

out, img, interface = map(pathlib.Path, sys.argv[1:])
# In the pictures' own pixels: left, top, right, bottom.
CUTS = {
    "layout": (66, 278, 1422, 1042),
    "characters": (0, 0, 1520, 1032),
    "theme-soe": (0, 0, 1120, 744),
    "theme-ore": (0, 0, 1120, 744),
    "theme-gallente": (0, 0, 1120, 744),
}

for path in sorted(out.glob("*.png")):
    picture = Image.open(path).convert("RGB")
    if path.stem == "previews":
        picture.resize((2080, 1170), Image.LANCZOS).save(img / "previews.webp", quality=86)
        picture.crop((708, 180, 3132, 2160)).resize((1080, 882), Image.LANCZOS).save(
            img / "previews-narrow.webp", quality=86
        )
        continue
    if path.stem in CUTS:
        picture = picture.crop(CUTS[path.stem])
    if path.stem == "layout":
        # Inside the monitor's edge, and fainter than the previews.
        drawn = Image.open(interface).convert("RGBA").resize((1348, 758), Image.LANCZOS)
        picture.paste(drawn, (4, 3), drawn.getchannel("A").point(lambda a: a * 7 // 10))
    picture.save(img / path.name, optimize=True)
    print(path.name, picture.width // 2, picture.height // 2)
