#!/usr/bin/env python3
"""Draws the site icons and the 1200x630 social card into public/."""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

PUBLIC = Path(__file__).resolve().parents[1] / "public"

BG = (13, 17, 23)
LINE = (48, 54, 61)
INK = (230, 237, 243)
MUTED = (154, 164, 176)
POWER = (168, 85, 247)

MONO = "/System/Library/Fonts/SFNSMono.ttf"
SANS = "/System/Library/Fonts/HelveticaNeue.ttc"


def notch(draw: ImageDraw.ImageDraw, x: float, y: float, s: float, fill, hole) -> None:
    """A checkout with the bottom-right corner removed."""
    radius = s * 0.18
    draw.rounded_rectangle((x, y, x + s, y + s), radius=radius, fill=fill)
    n = s * 0.34
    draw.rectangle((x + s - n, y + s - n, x + s, y + s), fill=hole)


def icon(size: int) -> Image.Image:
    s = 4
    img = Image.new("RGBA", (size * s, size * s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle((0, 0, size * s - 1, size * s - 1), radius=size * s * 0.22, fill=BG)
    pad = size * s * 0.24
    notch(draw, pad, pad, size * s - 2 * pad, INK, BG)
    return img.resize((size, size), Image.Resampling.LANCZOS)


def card() -> Image.Image:
    w, h = 1200, 630
    img = Image.new("RGB", (w, h), BG)
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle((48, 48, w - 48, h - 48), 28, outline=LINE, width=2)
    notch(draw, 118, 210, 200, INK, BG)
    title = ImageFont.truetype(SANS, 76, index=1)
    body = ImageFont.truetype(SANS, 34, index=0)
    mono = ImageFont.truetype(MONO, 26)
    x = 400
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
