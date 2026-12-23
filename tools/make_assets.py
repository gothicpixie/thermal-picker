"""Makes assets/characters.bin and the test photos in tests/photos.

    python3 tools/make_assets.py path/to/Roboto-Regular.ttf

Needs numpy and Pillow. Only needed again if the label font or layout changes.
The layout rules follow HTi's own app (see "How it works" in README.md).
"""

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
FONT = sys.argv[1]
W, H = 1280, 960
STRETCH = 1.4  # phone screens show the 4:3 picture taller than it is saved
SIZE = 33  # text size in photo pixels, before the stretch
K = 8  # draw this much larger, then shrink, for smooth edges

ADVANCE, CAP = 0.5615, 0.711  # Roboto digit width and height, in ems
CELL_W, CELL_H = 20, 40


def outlined(text, size, stroke, filled=False):
    """White-on-black text drawn as an outline, like Android's STROKE style."""
    font = ImageFont.truetype(FONT, round(size * K))
    # The phone prints the unit as one character, tighter than "°" then "F".
    number, degree, unit = text.partition("°")
    unit_at = font.getlength(number) + (0.26 * size * K if degree else 0)
    width = round(unit_at + font.getlength(unit))
    pieces = [(0, number + degree), (unit_at, unit)]
    pad = 4 * K
    box = (width + 2 * pad, round(size * K * 1.5))
    base = pad + round(size * K * CAP)

    def draw(grow):
        layer = Image.new("L", box, 0)
        for x, piece in pieces:
            ImageDraw.Draw(layer).text((pad + x, base), piece, font=font, fill=255, anchor="ls",
                                       stroke_width=grow, stroke_fill=255)
        return np.asarray(layer).astype(float) / 255

    outer = draw(round(stroke * K / 2))
    if not filled:
        # The stroke covers both sides of the edge: remove the glyph's core.
        core = np.asarray(Image.fromarray((draw(0) * 255).astype("u1")).resize(box)) / 255.0
        for _ in range(round(stroke * K / 2)):
            core = np.minimum.reduce([core, np.roll(core, 1, 0), np.roll(core, -1, 0),
                                      np.roll(core, 1, 1), np.roll(core, -1, 1)])
        outer = np.clip(outer - core, 0, 1)
    return outer, pad, base, width


def make_characters():
    """One CELL_W x CELL_H picture per character: exactly one advance wide, and
    from the top of a digit to the baseline."""
    cells = []
    for character in "0123456789.-":
        ink, pad, base, width = outlined(character, SIZE, 3, filled=True)
        cell = ink[base - round(CAP * SIZE * K):base, pad:pad + width]
        image = Image.fromarray((cell * 255).astype("u1")).resize((CELL_W, CELL_H), Image.BOX)
        cells.append(np.asarray(image))
    (ROOT / "assets").mkdir(exist_ok=True)
    (ROOT / "assets/characters.bin").write_bytes(np.stack(cells).tobytes())


def paint(photo, alpha, x, y, colour):
    """Blends `colour` into the photo with its top-left corner at x, y."""
    x, y = round(x), round(y)
    h, w = alpha.shape
    x0, y0, x1, y1 = max(x, 0), max(y, 0), min(x + w, W), min(y + h, H)
    if x0 >= x1 or y0 >= y1:
        return
    part = alpha[y0 - y:y1 - y, x0 - x:x1 - x, None]
    photo[y0:y1, x0:x1] = photo[y0:y1, x0:x1] * (1 - part) + np.array(colour) * part


def mark(photo, sx, sy, text, colour):
    x, y = sx * 5, sy * 5
    arm = 80 / 3
    # Each line is (left, top, width, height) from the middle of the mark.
    lines = [(-arm / 2, 0, arm, 0), (0, -arm / 2, 0, arm)]
    for cx in (-40, 40):
        for cy in (-40, 40):
            lines.append((min(cx, cx - np.sign(cx) * arm), cy, arm, 0))
            lines.append((cx, min(cy, cy - np.sign(cy) * arm), 0, arm))
    for left, top, w, h in lines:
        alpha = np.ones((round(h * STRETCH) + 2, round(w) + 2))
        paint(photo, alpha, x + left - 1, y + top * STRETCH - 1, colour)

    number, unit = text[:-1], text[-1]
    ink, pad, base, width = outlined(number + "°" + unit, SIZE, 2)
    left = min(max(x - width / K / 2, 0), W - width / K)
    # Android font metrics for Roboto: top -1.056 em, bottom 0.271 em.
    baseline = y / STRETCH + 40 + 1.056 * SIZE
    if baseline + 1.327 * SIZE > H / STRETCH:
        baseline = y / STRETCH - 40 - 0.271 * SIZE
    image = Image.fromarray((ink * 255).astype("u1"))
    image = image.resize((round(ink.shape[1] / K), round(ink.shape[0] / K * STRETCH)), Image.BOX)
    paint(photo, np.asarray(image) / 255.0, left - pad / K, (baseline - base / K) * STRETCH, colour)


def make_photo(name, cold, hot, cold_at, hot_at, unit="F", black_hot=False, quality=95, centre_level=0.0, gain=1.0):
    """A smooth scene whose true temperatures are known everywhere. With a
    `gain` above 1, the hottest spot is hotter than white can show."""
    yy, xx = np.mgrid[0:192, 0:256].astype(float)
    bump = lambda at, r: np.exp(-(((xx - at[0]) / r) ** 2 + ((yy - at[1]) / r) ** 2))
    level = 0.45 + 0.1 * np.sin(xx / 31) * np.cos(yy / 23) + centre_level * bump((128, 96), 40)
    # Close marks get narrow spots, so each still reaches its printed temperature.
    spot = min(22, np.hypot(cold_at[0] - hot_at[0], cold_at[1] - hot_at[1]) / 2.5)
    level = level * (1 - bump(hot_at, spot)) + bump(hot_at, spot)
    level = level * (1 - bump(cold_at, spot))
    celsius = cold + (hot - cold) * level
    grey = np.minimum(8 + 230 * level * gain, 254)
    if black_hot:
        grey = 255 - grey
    big = Image.fromarray(grey.astype("f4")).resize((W, H), Image.BICUBIC)
    photo = np.repeat(np.asarray(big)[..., None], 3, 2).astype(float)

    centre = celsius[96, 128]
    mark(photo, *cold_at, f"{cold:.1f}{unit}", (0, 255, 0))
    mark(photo, 128, 96, f"{centre:.1f}{unit}", (255, 255, 255))
    mark(photo, *hot_at, f"{hot:.1f}{unit}", (255, 0, 0))
    out = Image.fromarray(np.clip(photo.round(), 0, 255).astype("u1"))
    out.save(ROOT / f"tests/photos/{name}.jpg", quality=quality)

    # Boxes as left, top, right, bottom, then their true lowest, highest and average.
    boxes = [(0, 0, 255, 191), (0, 0, 99, 69), (150, 20, 250, 90), (20, 110, 110, 185), (140, 120, 250, 190)]
    spread = lambda b: celsius[b[1]:b[3] + 1, b[0]:b[2] + 1]
    probes = [(x, y) for x in range(20, 256, 43) for y in range(16, 192, 37)]
    return dict(name=name, unit=unit, cold=cold, hot=hot, centre=round(float(centre), 1),
                cold_at=cold_at, hot_at=hot_at,
                boxes=[[*b, round(float(spread(b).min()), 3), round(float(spread(b).max()), 3),
                        round(float(spread(b).mean()), 3)] for b in boxes],
                probes=[[x, y, round(float(celsius[y, x]), 3)] for x, y in probes])


make_characters()
if "--characters-only" not in sys.argv:
    photos = [
        make_photo("room", 68.5, 89.7, (110, 42), (40, 147)),
        make_photo("three_digits", 32.4, 210.3, (60, 60), (200, 100)),
        make_photo("negative_celsius", -12.6, 43.0, (190, 50), (60, 90), unit="C"),
        make_photo("label_at_left_and_right_edges", 7.2, 130.4, (3, 80), (252, 100)),
        make_photo("label_above_near_bottom", 20.3, 94.2, (70, 186), (180, 170), unit="C"),
        make_photo("black_hot", 61.4, 102.3, (90, 30), (50, 130), black_hot=True),
        make_photo("hard_jpeg", 55.0, 96.8, (200, 40), (60, 60), quality=60),
        make_photo("hot_behind_centre_label", 64.2, 98.9, (30, 30), (220, 140), centre_level=0.35),
        make_photo("hotter_than_white", 65.6, 112.4, (60, 50), (190, 130), gain=1.8),
        make_photo("hotter_than_white_cold_centre", 65.6, 112.4, (60, 50), (200, 150), gain=1.8, centre_level=-0.42),
    ]
    (ROOT / "tests/photos/truth.json").write_text(json.dumps(photos, indent=1) + "\n")
