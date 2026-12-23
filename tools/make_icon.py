"""Makes assets/icon.png and assets/icon.ico.

    python3 tools/make_icon.py

Needs numpy and Pillow.
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parent.parent / "assets"
SIZE = 1024
K = 2  # draw larger, then shrink, for smooth edges

n = SIZE * K
yy, xx = np.mgrid[0:n, 0:n] / n
heat = np.exp(-(((xx - 0.42) / 0.27) ** 2 + ((yy - 0.58) / 0.27) ** 2))
stops = np.linspace(0, 1, 5)
colours = [(22, 18, 60), (110, 25, 120), (215, 50, 75), (250, 150, 40), (255, 240, 170)]
picture = np.stack([np.interp(heat, stops, [c[i] for c in colours]) for i in range(3)], 2)
icon = Image.fromarray(picture.astype("u1")).convert("RGBA")

draw = ImageDraw.Draw(icon)
cx, cy, r, w = 0.6 * n, 0.4 * n, 0.15 * n, round(0.032 * n)
draw.ellipse([cx - r, cy - r, cx + r, cy + r], outline="white", width=w)
for dx, dy in [(1, 0), (-1, 0), (0, 1), (0, -1)]:
    draw.line([cx + dx * r, cy + dy * r, cx + dx * r * 1.65, cy + dy * r * 1.65], fill="white", width=w)

# macOS icons are a rounded square with a margin around it.
mask = Image.new("L", (n, n), 0)
edge = round(0.098 * n)
ImageDraw.Draw(mask).rounded_rectangle([edge, edge, n - edge, n - edge], round(0.18 * n), fill=255)
icon.putalpha(mask)
icon = icon.resize((SIZE, SIZE), Image.LANCZOS)
icon.resize((512, 512), Image.LANCZOS).save(ASSETS / "icon.png", optimize=True)
icon.save(ASSETS / "icon.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])
