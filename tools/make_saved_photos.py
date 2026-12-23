"""Makes the photos in tests/saved, as handheld cameras save them.

    python3 tools/make_saved_photos.py

Needs numpy and Pillow. The scene is made up. The formats follow what others found
out about them. The FLIR photo turns temperatures into the sensor's numbers with the
formula of the R package Thermimage. None of this uses the app's own decoder, so that
the tests compare two separate answers.
"""

import io
import json
import struct
from pathlib import Path

import numpy as np
from PIL import Image

FOLDER = Path(__file__).resolve().parent.parent / "tests/saved"
W, H = 96, 72
KELVIN = 273.15


def scene():
    """In °C: a room with something hot on the left and something cold on the right."""
    yy, xx = np.mgrid[0:H, 0:W].astype(float)
    bump = lambda x, y, r: np.exp(-(((xx - x) / r) ** 2 + ((yy - y) / r) ** 2))
    return 21 + yy / 24 + 60 * bump(25, 30, 9) - 24 * bump(70, 45, 12)


def jpeg(celsius, scale, exif=None):
    """The camera's own picture, in colours that the app cannot read."""
    level = (celsius - celsius.min()) / np.ptp(celsius)
    colours = np.stack([level, level**3, 1 - level], 2)
    image = Image.fromarray((colours * 255).astype("u1"))
    out = io.BytesIO()
    options = {"exif": exif} if exif else {}
    image.resize((W * scale, H * scale), Image.BICUBIC).save(out, "JPEG", quality=70, **options)
    return out.getvalue()


def flir(celsius):
    emissivity, distance, reflected, air, humidity = 0.95, 2.0, 20 + KELVIN, 22 + KELVIN, 0.5
    r1, b, f, o, r2 = 17096.453, 1428.0, 1.0, -342, 0.046642166
    a1, a2, b1, b2, x = 0.006569, 0.01262, -0.002276, -0.00667, 1.9

    # What the sensor sees of something this warm, through the air.
    t = air - KELVIN
    water = humidity * np.exp(1.5587 + 0.06939 * t - 0.00027816 * t**2 + 0.00000068455 * t**3)
    # Thermimage puts a window halfway, so the light crosses two times half of the air.
    path = lambda a, b: np.exp(-np.sqrt(distance / 2) * (a + b * np.sqrt(water)))
    through = (x * path(a1, b1) + (1 - x) * path(a2, b2)) ** 2
    glow = lambda kelvin: r1 / (r2 * (np.exp(b / kelvin) - f)) - o
    seen = emissivity * glow(celsius + KELVIN) + (1 - emissivity) * glow(reflected)
    raw = (through * seen + (1 - through) * glow(air)).round().astype("<u2")

    # The bytes of each number are the wrong way around for a PNG file.
    png = io.BytesIO()
    Image.fromarray(raw.byteswap().view("<u2")).save(png, "PNG")
    sensor = struct.pack(">H", 2) + struct.pack("<HH", W, H) + bytes(26) + png.getvalue()
    info = bytearray(1000)
    put = lambda at, *values: struct.pack_into(f"<{len(values)}f", info, at, *values)
    put(32, emissivity, distance, reflected, air, air, 1.0)
    put(60, humidity)
    put(88, r1, b, f)
    put(112, a1, a2, b1, b2, x)
    struct.pack_into("<if", info, 776, o, r2)

    records = [(1, sensor), (32, bytes(info))]
    start = 64 + 32 * len(records)
    index, body = b"", b""
    for kind, record in records:
        index += struct.pack(">HHIIIIIII", kind, 0, 0, 0, start + len(body), len(record), 0, 0, 0)
        body += record
    head = b"FFF\0" + b"THERMAL PICKER".ljust(16, b"\0")
    head += struct.pack(">IIII", 101, 64, len(records), len(records) + 1)
    data = head.ljust(64, b"\0") + index + body

    exif = Image.Exif()
    exif[271], exif[272] = "FLIR Systems AB", "FLIR E5"
    picture = jpeg(celsius, 3, exif)
    pieces = [data[i:i + 5000] for i in range(0, len(data), 5000)]
    segments = b""
    for i, piece in enumerate(pieces):
        name = b"FLIR\0\1" + bytes([i, len(pieces) - 1])
        segments += b"\xff\xe1" + struct.pack(">H", len(name) + 2 + len(piece)) + name + piece
    end = 4 + struct.unpack(">H", picture[4:6])[0]  # of the first segment
    return picture[:end] + segments + picture[end:]


def grey(celsius):
    return ((celsius - celsius.min()) / np.ptp(celsius) * 255).astype("u1").tobytes()


def hti(celsius):
    size = struct.pack("<HH", W, H)
    tenths = (celsius * 10).round().astype("<i2")
    text = lambda text: text.encode().ljust(20, b"\0")
    about = text("HT-04D") + text("2.5.1") + text("2026/12/23-12:00:00") + bytes(24)
    about += struct.pack("<IIII", 97, 0, 0, 50) + bytes(8)
    about = struct.pack("<I", len(about) + 4) + about
    return jpeg(celsius, 3) + jpeg(celsius, 2) + size + tenths.tobytes() + size + grey(celsius) + about


def irg(celsius):
    sixteenths = ((celsius + KELVIN) * 16).round().astype("<u2").tobytes()
    picture = jpeg(celsius, 2)
    head = b"\xca\xac" + struct.pack("<HIHHB", 128, W * H, H, W, 0)
    head += struct.pack("<IHHB", len(sixteenths), H, W, 0)
    head += struct.pack("<IHH", len(picture), H * 2, W * 2)
    head += struct.pack("<IIII", 9000, 293150, 293150, 10000)
    return head.ljust(126, b"\0") + b"\xac\xca" + grey(celsius) + sixteenths + picture


def main():
    FOLDER.mkdir(parents=True, exist_ok=True)
    celsius = scene()
    for name, make in [("flir.jpg", flir), ("hti.jpg", hti), ("infiray.irg", irg)]:
        (FOLDER / name).write_bytes(make(celsius))
    places = [(x, y) for x in range(5, W, 10) for y in range(4, H, 9)] + [(25, 30), (70, 45)]
    truth = [[x, y, round(float(celsius[y, x]), 3)] for x, y in places]
    (FOLDER / "truth.json").write_text(json.dumps(truth) + "\n")


main()
