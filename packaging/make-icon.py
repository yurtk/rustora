#!/usr/bin/env python3
"""Draws the RustOra icon ("Rust" over "Ora" on a red rounded square) and writes
packaging/icon.png (256 px: desktop window + AppImage), packaging/icon.ico (16-256 px: Windows .exe) and
ui/favicon.ico (16-64 px: web build).
Needs Pillow and the Noto Sans Bold font.  Run: python3 packaging/make-icon.py"""
import os
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
FONT = "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"
S = 1024  # drawn large, scaled down for smooth edges
TOP, BOTTOM = (224, 83, 61), (150, 36, 24)


def draw():
    m, r = 40, 210  # margin, corner radius
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = y / (S - 1)
        gd.line([(0, y), (S, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM)) + (255,))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle([m, m, S - m, S - m], r, fill=255)
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    img.paste(grad, mask=mask)

    # thin light rim along the top edge for a bit of depth
    rim = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(rim).rounded_rectangle([m, m, S - m, S - m], r, outline=(255, 255, 255, 60), width=10)
    img.alpha_composite(rim)

    # "Rust" over "Ora", the wider word ~70% of the icon wide, with a soft shadow; "Ora" in a pale warm tint
    words = [("Rust", (255, 255, 255, 255)), ("Ora", (255, 222, 200, 255))]
    size = 100
    while max(ImageFont.truetype(FONT, size + 4).getlength(w) for w, _ in words) < S * 0.70:
        size += 4
    font = ImageFont.truetype(FONT, size)
    asc, desc = font.getmetrics()
    cap = font.getbbox("R")[3] - font.getbbox("R")[1]  # height of a capital
    gap = cap * 0.42
    block = 2 * cap + gap
    top = (S - block) / 2 - S * 0.015
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    pos = []
    for i, (w, colour) in enumerate(words):
        x = (S - font.getlength(w)) / 2
        y = top + i * (cap + gap) - font.getbbox("R")[1]  # baseline-aligned on the capital's top
        pos.append((x, y, w, colour))
        sd.text((x + 8, y + 14), w, font=font, fill=(60, 10, 5, 140))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(14)))
    d = ImageDraw.Draw(img)
    for x, y, w, colour in pos:
        d.text((x, y), w, font=font, fill=colour)
    return img


def main():
    img = draw()
    big = img.resize((256, 256), Image.LANCZOS)
    big.save(os.path.join(ROOT, "packaging", "icon.png"))
    big.save(os.path.join(ROOT, "ui", "favicon.ico"), sizes=[(16, 16), (32, 32), (48, 48), (64, 64)])
    # Windows .exe icon (embedded by ui/build.rs)
    big.save(os.path.join(ROOT, "packaging", "icon.ico"), sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])


if __name__ == "__main__":
    main()
