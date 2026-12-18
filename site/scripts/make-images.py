#!/usr/bin/env python3
"""Rasterize the PNG icons and the social card from public/latch.svg.

There is no SVG renderer in the tool chain, so this reads the three symbols
(#keeper, #bolt, #notch) straight out of latch.svg and draws them with Pillow.
It understands what the mark uses: <rect> with rx, and <path> made of M, H, V,
L and Z in absolute coordinates on the 16 x 16 grid. Run it after changing
latch.svg:

    python3 scripts/make-images.py

Needs Pillow. The social card's type is Inter Display, the closest free face
to Segoe UI Variable on a machine without Windows fonts; set LATCH_OG_FONT to a
.otf or .ttf path to use another.
"""

from __future__ import annotations

import os
import re
import xml.etree.ElementTree as ET
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

PUBLIC = Path(__file__).resolve().parent.parent / "public"
SVG_NS = "{http://www.w3.org/2000/svg}"
GRID = 16
THROW = 4  # units the bolt moves when engaged; matches --throw in tokens.css
SUPERSAMPLE = 8

# docs/DESIGN.md, dark column.
PAPER = (22, 22, 22)
INK = (236, 236, 234)
MUTED = (154, 154, 150)
BRASS = (212, 173, 98)


def read_symbols() -> dict[str, list[ET.Element]]:
    tree = ET.parse(PUBLIC / "latch.svg")
    symbols = {}
    for symbol in tree.iter(f"{SVG_NS}symbol"):
        symbols[symbol.get("id")] = list(symbol)
    for name in ("keeper", "bolt", "notch"):
        if name not in symbols:
            raise SystemExit(f"latch.svg has no <symbol id='{name}'>")
    return symbols


def path_points(d: str) -> list[tuple[float, float]]:
    tokens = re.findall(r"[MHVLZ]|-?\d+(?:\.\d+)?", d)
    points: list[tuple[float, float]] = []
    x = y = 0.0
    i = 0
    command = ""
    while i < len(tokens):
        if tokens[i].isalpha():
            command = tokens[i]
            i += 1
            if command == "Z":
                continue
        if command in ("M", "L"):
            x, y = float(tokens[i]), float(tokens[i + 1])
            i += 2
        elif command == "H":
            x = float(tokens[i])
            i += 1
        elif command == "V":
            y = float(tokens[i])
            i += 1
        else:
            raise SystemExit(f"latch.svg path uses an unsupported command: {command}")
        points.append((x, y))
    return points


def draw_symbol(draw, shapes, colour, scale, ox, oy, dx=0.0):
    def at(px, py):
        return (ox + (px + dx) * scale, oy + py * scale)

    for shape in shapes:
        tag = shape.tag.removeprefix(SVG_NS)
        if tag == "rect":
            x, y = float(shape.get("x", 0)), float(shape.get("y", 0))
            w, h = float(shape.get("width")), float(shape.get("height"))
            r = float(shape.get("rx", 0)) * scale
            draw.rounded_rectangle([at(x, y), at(x + w, y + h)], radius=r, fill=colour)
        elif tag == "path":
            draw.polygon([at(px, py) for px, py in path_points(shape.get("d"))], fill=colour)


def draw_mark(img, symbols, box, engaged=True):
    """Draw the mark into box = (left, top, size) on an RGBA image."""
    left, top, size = box
    ss = Image.new("RGBA", (img.width * SUPERSAMPLE, img.height * SUPERSAMPLE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(ss)
    scale = size * SUPERSAMPLE / GRID
    ox, oy = left * SUPERSAMPLE, top * SUPERSAMPLE
    draw_symbol(draw, symbols["keeper"], INK, scale, ox, oy)
    draw_symbol(draw, symbols["bolt"], BRASS if engaged else INK, scale, ox, oy, THROW if engaged else 0)
    ss = ss.resize(img.size, Image.LANCZOS)
    img.alpha_composite(ss)


def icon(symbols, size, name, inset):
    img = Image.new("RGBA", (size, size), PAPER + (255,))
    mark = round(size * (1 - 2 * inset))
    draw_mark(img, symbols, ((size - mark) / 2, (size - mark) / 2, mark))
    img.convert("RGB").save(PUBLIC / name, optimize=True)


def font(size, weight):
    custom = os.environ.get("LATCH_OG_FONT")
    path = custom or f"/usr/share/fonts/opentype/inter/InterDisplay-{weight}.otf"
    return ImageFont.truetype(path, size)


def social_card(symbols):
    w, h = 1200, 630
    img = Image.new("RGBA", (w, h), PAPER + (255,))
    draw_mark(img, symbols, (40, 171, 288))
    draw = ImageDraw.Draw(img)
    draw.text((400, 214), "Latch", font=font(92, "SemiBold"), fill=INK)
    body = font(36, "Regular")
    draw.text((404, 342), "Turns HDR on when your game starts.", font=body, fill=MUTED)
    draw.text((404, 396), "Switches your Sonar preset, then puts both back.", font=body, fill=MUTED)
    img.convert("RGB").save(PUBLIC / "og.png", optimize=True)


def main():
    symbols = read_symbols()
    icon(symbols, 192, "icon-192.png", 0.18)
    icon(symbols, 512, "icon-512.png", 0.18)
    icon(symbols, 180, "apple-touch-icon.png", 0.16)
    social_card(symbols)
    print("wrote icon-192.png, icon-512.png, apple-touch-icon.png, og.png")


if __name__ == "__main__":
    main()
