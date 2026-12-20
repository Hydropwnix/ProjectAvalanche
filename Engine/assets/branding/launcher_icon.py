#!/usr/bin/env python3
"""The program icon from the Project Avalanche logo's crystal.

    python3 Engine/assets/branding/launcher_icon.py [Docs/Logo/Logo/Project_Avalanche_Logo.svg]

The logo's "Crystal" layer embeds the crystal as a 1040 x 1120 PNG whose opaque part is 1024 x 1062 at (8, 14). That
part, scaled to 890 x 923 (the same shape, 0.869), is placed at (67, 40) in a 1024-pixel square: where the earlier icon
had its triangle. Written from it, every file the same on every run (no metadata):

- launcher_icon_1024.png: the square (the Linux menu entry scales it to the theme's sizes);
- launcher_icon.ico: 16, 20, 24, 32, 40, 48, 64, 128 and 256 pixels, each a PNG scaled from the square (Lanczos);
- launcher_icon_256.png: the .ico's 256-pixel PNG, the same bytes (the window's icon);
- Engine/tools/installer/pictures/setup.ico: the same .ico (Setup's icon).

Needs ImageMagick 7 (`magick`).
"""

import base64
import re
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SOURCE = ROOT / "Docs/Logo/Logo/Project_Avalanche_Logo.svg"
SETUP_ICO = ROOT / "Engine/tools/installer/pictures/setup.ico"

CRYSTAL_SIZE = (1040, 1120)
CRYSTAL_OPAQUE = "1024x1062+8+14"
PLACED = (890, 923, 67, 40)
SQUARE = 1024
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
PNG_OUT = ["-strip", "-define", "png:exclude-chunks=date,time", "-define", "png:compression-level=9"]


def magick(args: list[str], data: bytes) -> bytes:
    return subprocess.run(["magick", *args], input=data, capture_output=True, check=True).stdout


def crystal(svg: str) -> bytes:
    """The PNG embedded in the logo's "Crystal" layer."""
    layer = re.search(r'inkscape:label="Crystal".*?xlink:href="data:image/png;base64,([A-Za-z0-9+/=]+)"', svg, re.S)
    if layer is None:
        sys.exit("no PNG in the logo's Crystal layer")
    png = base64.b64decode(layer.group(1))
    size = struct.unpack(">II", png[16:24])
    if size != CRYSTAL_SIZE:
        sys.exit(f"the crystal is {size[0]} x {size[1]}, expected {CRYSTAL_SIZE[0]} x {CRYSTAL_SIZE[1]}")
    opaque = magick(["png:-", "-alpha", "extract", "-threshold", "0", "-trim", "-format", "%wx%h%O", "info:"], png)
    if opaque.decode() != CRYSTAL_OPAQUE:
        sys.exit(f"the crystal's opaque part is {opaque.decode()}, expected {CRYSTAL_OPAQUE}")
    return png


def ico(pngs: list[tuple[int, bytes]]) -> bytes:
    """An .ico of PNG images (ICONDIR, one ICONDIRENTRY per image, the PNGs in order)."""
    out = struct.pack("<HHH", 0, 1, len(pngs))
    offset = 6 + 16 * len(pngs)
    for size, png in pngs:
        side = 0 if size == 256 else size
        out += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
    return out + b"".join(png for _, png in pngs)


def main() -> None:
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else SOURCE
    w, h, x, y = PLACED
    square = magick(
        ["png:-", "-crop", CRYSTAL_OPAQUE, "+repage", "-filter", "Lanczos", "-resize", f"{w}x{h}!",
         "-background", "none", "-gravity", "NorthWest", "-extent", f"{SQUARE}x{SQUARE}-{x}-{y}", *PNG_OUT, "png32:-"],
        crystal(source.read_text(encoding="utf-8")),
    )
    pngs = [(n, magick(["png:-", "-filter", "Lanczos", "-resize", f"{n}x{n}", *PNG_OUT, "png32:-"], square))
            for n in ICO_SIZES]
    icon = ico(pngs)
    for path, data in ((HERE / "launcher_icon_1024.png", square), (HERE / "launcher_icon.ico", icon),
                       (HERE / "launcher_icon_256.png", pngs[-1][1]), (SETUP_ICO, icon)):
        path.write_bytes(data)
        print(f"{path.relative_to(ROOT)}: {len(data):,} bytes")


if __name__ == "__main__":
    main()
