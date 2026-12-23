"""Makes the icons in assets/.

    python3 tools/make_icon.py

Needs numpy and Pillow.
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parent.parent / "assets"
SIZE = 1024
K = 2  # draw larger, then shrink, for smooth edges
EDGE = 0.098  # macOS icons have a margin around them


def draw_square(low, high):
    """The picture between two coordinates, where 0 to 1 is a macOS icon with its margin."""
    n = SIZE * K
    scale = n / (high - low)
    yy, xx = np.mgrid[0:n, 0:n] / scale + low
    heat = np.exp(-(((xx - 0.42) / 0.27) ** 2 + ((yy - 0.58) / 0.27) ** 2))
    stops = np.linspace(0, 1, 5)
    colours = [(22, 18, 60), (110, 25, 120), (215, 50, 75), (250, 150, 40), (255, 240, 170)]
    picture = np.stack([np.interp(heat, stops, [c[i] for c in colours]) for i in range(3)], 2)
    icon = Image.fromarray(picture.astype("u1"))

    draw = ImageDraw.Draw(icon)
    cx, cy, r, w = (0.6 - low) * scale, (0.4 - low) * scale, 0.15 * scale, round(0.032 * scale)
    draw.ellipse([cx - r, cy - r, cx + r, cy + r], outline="white", width=w)
    for dx, dy in [(1, 0), (-1, 0), (0, 1), (0, -1)]:
        line = [cx + dx * r, cy + dy * r, cx + dx * r * 1.65, cy + dy * r * 1.65]
        draw.line(line, fill="white", width=w)
    return icon


def shrink(icon, size):
    return icon.resize((size, size), Image.LANCZOS)


# macOS and Windows show the picture as it is: a rounded square.
icon = draw_square(0, 1).convert("RGBA")
n = icon.width
mask = Image.new("L", (n, n), 0)
edge = round(EDGE * n)
ImageDraw.Draw(mask).rounded_rectangle([edge, edge, n - edge, n - edge], round(0.18 * n), fill=255)
icon.putalpha(mask)
icon = shrink(icon, SIZE)
shrink(icon, 512).save(ASSETS / "icon.png", optimize=True)
icon.save(ASSETS / "icon.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])

# iOS and Android cut the shape out themselves. Android shows only the middle two thirds.
shrink(draw_square(EDGE, 1 - EDGE), 1024).save(ASSETS / "icon_ios.png", optimize=True)
shown = 1 - 2 * EDGE
margin = shown / 4
android = draw_square(EDGE - margin, 1 - EDGE + margin)
shrink(android, 432).save(ASSETS / "icon_android.png", optimize=True)
