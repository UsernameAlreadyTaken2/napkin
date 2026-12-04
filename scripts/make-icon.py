#!/usr/bin/env python3
"""Draws Napkin's app icon as a Windows .ico (16 to 256 px), matching scripts/make-icon.swift.

Usage: python3 scripts/make-icon.py crates/napkin-app/assets/napkin.ico
Needs Pillow. The result is committed, so Windows builds do not need Python.

Windows icons have no macOS grid margin, so the drawing is cropped closer to the body.
"""

import sys

from PIL import Image, ImageDraw, ImageFilter

SIZE = 1024
CROP = 72  # pixels trimmed from each side of the 1024 canvas (the macOS grid margin is 100)
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]


def rgb(hex_value, alpha=255):
    return ((hex_value >> 16) & 0xFF, (hex_value >> 8) & 0xFF, hex_value & 0xFF, alpha)


def box(x, y, w, h):
    """A rectangle in the Swift script's bottom-up coordinates, as Pillow's top-down box."""
    return (x, SIZE - (y + h), x + w, SIZE - y)


def shadow(mask, offset_y, blur, alpha):
    """A blurred black copy of `mask`, moved down by `offset_y` pixels."""
    layer = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    tint = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 255))
    faded = mask.point(lambda value: value * alpha // 255)
    layer.paste(tint, (0, offset_y), faded)
    return layer.filter(ImageFilter.GaussianBlur(blur / 2))


def draw():
    canvas = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    # Background squircle with a soft shadow and a top-to-bottom gradient.
    body_mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(body_mask).rounded_rectangle(box(100, 100, 824, 824), radius=185, fill=255)
    canvas.alpha_composite(shadow(body_mask, 10, 28, int(0.28 * 255)))
    gradient = Image.new("RGBA", (SIZE, SIZE))
    top, bottom = rgb(0x34373D), rgb(0x1F2124)
    gradient_draw = ImageDraw.Draw(gradient)
    for row in range(100, 925):
        t = (row - 100) / 824
        gradient_draw.line(
            [(0, row), (SIZE, row)],
            fill=tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)),
        )
    canvas.paste(gradient, (0, 0), body_mask)

    # The napkin: a paper sheet with ruled lines, typed strokes and teal results.
    sheet = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    sheet_mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(sheet_mask).rounded_rectangle(box(222, 196, 580, 632), radius=34, fill=255)
    sheet.alpha_composite(shadow(sheet_mask, 14, 30, int(0.35 * 255)))
    paper = ImageDraw.Draw(sheet)
    paper.rounded_rectangle(box(222, 196, 580, 632), radius=34, fill=rgb(0xFBF6EA))
    for index, (width, has_result) in enumerate([(250, False), (210, True), (280, True), (170, True)]):
        y = 690 - index * 118
        paper.rectangle(box(262, y - 30, 500, 4), fill=rgb(0xE6DCC6))
        paper.rounded_rectangle(box(270, y, width, 34), radius=17, fill=rgb(0x3A3D43))
        if has_result:
            paper.rounded_rectangle(box(640, y, 112, 34), radius=17, fill=rgb(0x2F9D80))
    # CoreGraphics rotates by -0.06 rad with y pointing up: clockwise on screen.
    sheet = sheet.rotate(-3.4377, resample=Image.BICUBIC, center=(512, 512))
    canvas.alpha_composite(sheet)

    return canvas.crop((CROP, CROP, SIZE - CROP, SIZE - CROP))


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: make-icon.py <out.ico>")
    icon = draw()
    frames = [icon.resize((size, size), Image.LANCZOS) for size in ICO_SIZES]
    frames[-1].save(sys.argv[1], format="ICO", sizes=[(s, s) for s in ICO_SIZES], append_images=frames[:-1])


if __name__ == "__main__":
    main()
