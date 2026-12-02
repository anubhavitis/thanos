#!/usr/bin/env python3
"""Draws the site icons and the 1200x630 social card into public/."""
import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

PUBLIC = Path(__file__).resolve().parents[1] / "public"

BG = (13, 17, 23)
LINE = (48, 54, 61)
INK = (230, 237, 243)
MUTED = (154, 164, 176)
POWER = (168, 85, 247)
STONES = [
    (59, 130, 246),  # space
    (250, 204, 21),  # mind
    (239, 68, 68),  # reality
    (168, 85, 247),  # power
    (34, 197, 94),  # time
    (249, 115, 22),  # soul
]

MONO = "/System/Library/Fonts/SFNSMono.ttf"
SANS = "/System/Library/Fonts/HelveticaNeue.ttc"


def diamond(draw: ImageDraw.ImageDraw, cx: float, cy: float, r: float, fill) -> None:
    draw.polygon([(cx, cy - r), (cx + r * 0.8, cy), (cx, cy + r), (cx - r * 0.8, cy)], fill=fill)


def ring(draw: ImageDraw.ImageDraw, cx: float, cy: float, radius: float, gem: float) -> None:
    for i, color in enumerate(STONES):
        a = -math.pi / 2 + i * math.tau / 6
        diamond(draw, cx + radius * math.cos(a), cy + radius * math.sin(a), gem, color)


def icon(size: int) -> Image.Image:
    s = 4  # supersample, then shrink for smooth edges
    img = Image.new("RGBA", (size * s, size * s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle((0, 0, size * s - 1, size * s - 1), radius=size * s * 0.22, fill=BG)
    c = size * s / 2
    ring(draw, c, c, size * s * 0.3, size * s * 0.11)
    return img.resize((size, size), Image.Resampling.LANCZOS)


def card() -> Image.Image:
    w, h = 1200, 630
    img = Image.new("RGB", (w, h), BG)
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle((48, 48, w - 48, h - 48), 28, outline=LINE, width=2)
    ring(draw, 210, 315, 92, 30)
    title = ImageFont.truetype(SANS, 76, index=1)
    body = ImageFont.truetype(SANS, 34, index=0)
    mono = ImageFont.truetype(MONO, 26)
    x = 380
    draw.text((x, 190), "thanos", font=title, fill=INK)
    draw.multiline_text(
        (x, 296),
        "Snaps node_modules and Rust target/\nin git checkouts you stopped touching.",
        font=body,
        fill=MUTED,
        spacing=12,
    )
    draw.text((x, 430), "brew install anubhavitis/thanos/thanos", font=mono, fill=POWER)
    return img


def main() -> None:
    icon(32).save(PUBLIC / "icon32.png")
    icon(128).save(PUBLIC / "icon128.png")
    icon(180).save(PUBLIC / "apple-touch-icon.png")
    card().save(PUBLIC / "og.png")
    print(PUBLIC)


if __name__ == "__main__":
    main()
