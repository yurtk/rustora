#!/usr/bin/env python3
"""Draws the RustOra icon ("SQL" on a red rounded square, with faint editor lines below) and writes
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

    # "SQL", as wide as ~72% of the icon, with a soft shadow
    text = "SQL"
    size = 100
    while ImageFont.truetype(FONT, size + 4).getlength(text) < S * 0.72:
        size += 4
    font = ImageFont.truetype(FONT, size)
    x0, y0, x1, y1 = font.getbbox(text)
    tx, ty = (S - (x1 - x0)) / 2 - x0, S * 0.40 - (y1 - y0) / 2 - y0
    shadow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).text((tx + 8, ty + 14), text, font=font, fill=(60, 10, 5, 140))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(14)))
    ImageDraw.Draw(img).text((tx, ty), text, font=font, fill=(255, 255, 255, 255))

    # editor lines under the text: a short indented one, a long one, with a caret
    lines = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ld = ImageDraw.Draw(lines)
    h, left = 38, 190
    ld.rounded_rectangle([left, 690, left + 470, 690 + h], h // 2, fill=(255, 255, 255, 120))
    ld.rounded_rectangle([left + 90, 760, left + 520, 760 + h], h // 2, fill=(255, 255, 255, 90))
    ld.rounded_rectangle([left + 550, 745, left + 572, 760 + h + 15], 8, fill=(255, 255, 255, 230))
    img.alpha_composite(lines)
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
