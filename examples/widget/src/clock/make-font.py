"""Draws Mercury Digits, the font of this example, from nothing but the numbers
below. MIT, like everything here.

    pip install fonttools brotli
    python make-font.py
"""
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

UNITS, WIDTH, HEIGHT = 1000, 560, 700
LEFT, RIGHT, STROKE, GAP, LEAN = 70, 490, 74, 14, 0.09
MIDDLE = HEIGHT // 2

# A digit is made of bars with pointed ends:   a
#                                            f   b
#                                              g
#                                            e   c
#                                              d
DIGITS = ["abcdef", "bc", "abged", "abgcd", "fgbc", "afgcd", "afgedc", "abc", "abcdefg", "abcdfg"]
NAMES = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"]


def bar(name):
    half = STROKE / 2
    if name in "adg":
        y = {"a": HEIGHT - half, "g": MIDDLE, "d": half}[name]
        x0, x1 = LEFT + half + GAP, RIGHT - half - GAP
        return [(x0, y), (x0 + half, y + half), (x1 - half, y + half), (x1, y), (x1 - half, y - half), (x0 + half, y - half)]
    x = RIGHT - half if name in "bc" else LEFT + half
    y0, y1 = (MIDDLE + GAP, HEIGHT - half - GAP) if name in "bf" else (half + GAP, MIDDLE - GAP)
    return [(x, y0), (x - half, y0 + half), (x - half, y1 - half), (x, y1), (x + half, y1 - half), (x + half, y0 + half)]


def glyph(*shapes):
    pen = TTGlyphPen(None)
    for points in shapes:
        points = [(round(x + LEAN * y), round(y)) for x, y in points]
        pen.moveTo(points[0])
        for point in points[1:]:
            pen.lineTo(point)
        pen.closePath()
    return pen.glyph()


def dot(y):
    x, r = 120, STROKE * 0.62
    return [(x - r, y), (x, y + r), (x + r, y), (x, y - r)]


glyphs = {".notdef": glyph(bar("a"), bar("d")), "space": glyph(), "colon": glyph(dot(200), dot(500))}
glyphs |= {name: glyph(*(bar(b) for b in bars)) for name, bars in zip(NAMES, DIGITS, strict=True)}
widths = dict.fromkeys(glyphs, WIDTH) | {"colon": 240, "space": 240}

font = FontBuilder(UNITS, isTTF=True)
font.setupGlyphOrder(list(glyphs))
font.setupCharacterMap({0x20: "space", 0x3A: "colon"} | {0x30 + at: name for at, name in enumerate(NAMES)})
font.setupGlyf(glyphs)
font.setupHorizontalMetrics({name: (width, 0) for name, width in widths.items()})
font.setupHorizontalHeader(ascent=800, descent=-200)
font.setupNameTable({"familyName": "Mercury Digits", "styleName": "Regular", "version": "1.000",
                     "copyright": "Astraive, MIT License", "licenseDescription": "MIT License"})
font.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
font.setupPost(isFixedPitch=0)
# The same bytes each time.
font.updateHead(created=3849000000, modified=3849000000)
font.font.recalcTimestamp = False
font.font.flavor = "woff2"
target = Path(__file__).with_name("mercury-digits.woff2")
font.save(target)
print(f"{target.name}: {target.stat().st_size} bytes")
