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
# The key (without its shadow) is made 74 % of the tile wide and centred from left to right; its
# height in the tile is the launcher's, whose middle is at 54 of 108 units.
obj = Image.open(src).convert('RGBA')
u = obj.width / 108
solid = Image.merge('RGB', obj.split()[:3]).convert('L').point(lambda v: 255 if v > 110 else 0)
solid.paste(0, mask=obj.getchannel('A').point(lambda v: 0 if v > 200 else 255))
left, _, right, _ = solid.getbbox()
side = (right - left) / 0.74
x, y = (left + right - side) / 2, 54 * u - side / 2
tile.alpha_composite(obj.resize((S, S), Image.LANCZOS, box=(x, y, x + side, y + side)))
m = Image.new('L', (S, S), 0)
ImageDraw.Draw(m).rounded_rectangle([0, 0, S - 1, S - 1], radius=58 * 4, fill=255)
tile.putalpha(m)
tile.resize((256, 256), Image.LANCZOS).save(out)
