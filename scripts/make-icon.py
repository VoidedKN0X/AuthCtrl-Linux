#!/usr/bin/env python3
"""Draws AuthCtrl's app icon in the Ctrl style: the Android launcher's key (its night-theme
foreground, data/icons/launcher-object.webp) on the dark Ctrl launcher tile (the Android tile's
#3A3C42 to #232428 gradient), with rounded corners.
   python3 -I scripts/make-icon.py data/icons/launcher-object.webp data/icons/com.vknxworks.AuthCtrl.png"""
import sys
from PIL import Image, ImageDraw
S = 1024
src, out = sys.argv[1], sys.argv[2]
top, bot = (0x3A, 0x3C, 0x42), (0x23, 0x24, 0x28)
tile = Image.new('RGBA', (S, S))
d = ImageDraw.Draw(tile)
# The gradient runs from 18/108 to 90/108 of the height, as in ic_launcher_tile.xml.
y0, y1 = S * 18 / 108, S * 90 / 108
for y in range(S):
    f = min(1, max(0, (y - y0) / (y1 - y0)))
    d.line([(0, y), (S, y)], fill=tuple(round(top[i] + (bot[i] - top[i]) * f) for i in range(3)) + (255,))
# The adaptive icon's foreground is 108 units with the safe zone in the middle 72: scale it so the
# 108-unit layer covers the whole tile, as a launcher shows it.
obj = Image.open(src).convert('RGBA').resize((S, S), Image.LANCZOS)
tile.alpha_composite(obj)
m = Image.new('L', (S, S), 0)
ImageDraw.Draw(m).rounded_rectangle([0, 0, S - 1, S - 1], radius=58 * 4, fill=255)
tile.putalpha(m)
tile.resize((256, 256), Image.LANCZOS).save(out)
