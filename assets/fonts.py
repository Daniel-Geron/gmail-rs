"""Makes assets/GoogleSans.ttf and assets/Roboto.ttf: the fonts of Gmail's own page, which mails can
use there too. They're taken from Google Fonts (SIL Open Font License 1.1, see OFL-GoogleSans.txt and
OFL-Roboto.txt), with only the letters the app needs. What isn't in there comes from Windows' fonts.

    python assets/fonts.py "GoogleSans[GRAD,opsz,wght].ttf"
    python assets/fonts.py "Roboto[wdth,wght].ttf"

(from https://github.com/google/fonts, folders ofl/googlesans and ofl/roboto; needs fontTools)
"""
import io
import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

RANGES = [
    (0x0020, 0x007E), (0x00A0, 0x024F),  # Latin
    (0x02B9, 0x02DD), (0x0300, 0x036F),  # accents
    (0x0370, 0x03FF),  # Greek
    (0x0400, 0x052F),  # Cyrillic
    (0x0590, 0x05FF), (0xFB1D, 0xFB4F),  # Hebrew
    (0x1E00, 0x1EFF),  # Vietnamese
    (0x2010, 0x205E), (0x2070, 0x209C), (0x20A0, 0x20C0), (0x2100, 0x2183),  # punctuation, currencies
    (0x2212, 0x2212), (0x2215, 0x2215), (0x2248, 0x2248), (0x2260, 0x2260), (0x2264, 0x2265),
]

font = TTFont(sys.argv[1])
name = font["name"].getDebugName(1).replace(" ", "")
opt = subset.Options()
opt.layout_features = ["ccmp", "kern", "liga", "locl", "mark", "mkmk", "calt"]
opt.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14, 16, 17]
opt.notdef_outline = True
opt.hinting = False
s = subset.Subsetter(opt)
s.populate(unicodes=[c for a, b in RANGES for c in range(a, b + 1)])
s.subset(font)
small = io.BytesIO()
font.save(small)
# (weight and size stay adjustable: that's one file for all of them)
font = instantiateVariableFont(TTFont(small), {"GoogleSans": {"GRAD": 0}, "Roboto": {"wdth": 100, "wght": (400, 700)}}[name])
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), name + ".ttf")
font.save(out)
print(out, os.path.getsize(out), "bytes,", len(font.getBestCmap()), "characters", [(a.axisTag, a.minValue, a.maxValue) for a in font["fvar"].axes])
