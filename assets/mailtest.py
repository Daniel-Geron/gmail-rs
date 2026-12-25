"""Writes the numbers in src/mailtest.txt: where a browser puts every word, picture and colored box of
the made-up mails in it, in a page 900 pixels wide with the looks Gmail gives mails.

    python assets/mailtest.py <chrome or chromium's headless shell> [part of a name]

A case is "## name", the mail, and one line with the numbers ("= ..."), which this script makes. The
pictures are https://x.com/big.png (600 by 200), https://x.com/small.png (40 by 20), and two whose
quarters have colors of their own: https://x.com/quad.png (40 by 20) and https://x.com/large.png (400
by 200). Nothing is loaded from the net: the browser runs without one. Cases whose name begins with
"drawn" are about what positions don't show: they get colors instead, of pixels near the edges of
what's drawn. (Those need Pillow.)
"""
import base64
import html
import json
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
import zlib
from concurrent.futures import ThreadPoolExecutor

here = os.path.dirname(os.path.abspath(__file__))
path = os.path.join(here, "..", "src", "mailtest.txt")


def png(w, h, color=lambda x, y: (128, 128, 128)):
    part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    rows = b"".join(b"\0" + b"".join(bytes(color(x, y)) for x in range(w)) for y in range(h))
    data = b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b"")
    return "data:image/png;base64," + base64.b64encode(data).decode()


def quarters(w, h):
    return png(w, h, lambda x, y: ((220, 40, 40), (40, 160, 60), (40, 70, 200), (240, 200, 40))[2 * (y >= h // 2) + (x >= w // 2)])


PICTURES = {"big": png(600, 200), "small": png(40, 20), "quad": quarters(40, 20), "large": quarters(400, 200)}


def face(name, file):
    data = base64.b64encode(open(os.path.join(here, file), "rb").read()).decode()
    return "@font-face{font-family:'%s';font-weight:400 700;src:url(data:font/ttf;base64,%s)}" % (name, data)


CSS = "<style>" + face("Google Sans", "GoogleSans.ttf") + face("Roboto", "Roboto.ttf") + (
    "html{font:small/1.5 Arial,Helvetica,sans-serif;color:#222}body{overflow-wrap:break-word}a{color:#15c}"
    "html{width:900px!important}body{margin:0!important}</style>"
)
JS = r"""<script>addEventListener('load', () => document.fonts.ready.then(() => {
const out = [], round = v => Math.round(v * 10) / 10;
const seen = e => { for (; e && e.nodeType == 1; e = e.parentElement) { const s = getComputedStyle(e); if (s.display == 'none' || s.visibility == 'hidden') return false } return true };
const box = r => [r.left, r.top, r.width, r.height].map(round).join(' ');
const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); let n;
while (n = walk.nextNode()) {
  if (!seen(n.parentElement)) continue;
  for (const m of n.data.matchAll(/[^ \t\r\n]+/g)) {
    const g = document.createRange(); g.setStart(n, m.index); g.setEnd(n, m.index + m[0].length);
    const r = [...g.getClientRects()];
    if (r.length && r[0].height > 1.5) out.push(m[0] + ' ' + round(Math.min(...r.filter(q => Math.abs(q.top - r[0].top) < 1).map(q => q.left))) + ' ' + round(r[0].top));
  }
}
for (const e of document.body.querySelectorAll('img')) if (seen(e)) {
  // (without its frame)
  const r = e.getBoundingClientRect(), s = getComputedStyle(e), n = k => parseFloat(s[k + 'Width'] || s[k]);
  const [l, t] = [n('borderLeft') + n('paddingLeft'), n('borderTop') + n('paddingTop')];
  const q = {left: r.left + l, top: r.top + t, width: r.width - l - n('borderRight') - n('paddingRight'), height: r.height - t - n('borderBottom') - n('paddingBottom')};
  if (q.width > 2 && q.height > 2) out.push('[] ' + box(q));
}
for (const e of [document.body, ...document.body.querySelectorAll('*')]) {
  const c = getComputedStyle(e).backgroundColor.match(/[\d.]+/g).map(Number);
  if (seen(e) && c.length < 4) for (const r of e.getClientRects()) if (r.width > .5 && r.height > .5) out.push('#' + c.map(v => v.toString(16).padStart(2, '0')).join('') + ' ' + box(r));
}
const s = JSON.stringify(out); document.documentElement.innerHTML = '<head></head><body></body>';
const p = document.createElement('pre'); p.textContent = '@@' + s + '@@'; document.body.appendChild(p);
}))</script>"""


def browse(mail, *more):
    """What the browser says to a page."""
    for name, data in PICTURES.items():
        mail = mail.replace("https://x.com/%s.png" % name, data)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        page = os.path.join(t, "mail.html")
        with open(page, "w", encoding="utf-8") as f:
            f.write("<!doctype html><meta charset=utf-8>" + CSS + mail)
        args = ["--headless", "--hide-scrollbars", "--disable-gpu", "--force-device-scale-factor=1", "--user-data-dir=" + os.path.join(t, "u"), "--host-resolver-rules=MAP * ~NOTFOUND", "--virtual-time-budget=3000", *more]
        return subprocess.run([sys.argv[1], *args, "file:///" + page.replace("\\", "/")], capture_output=True, timeout=60).stdout.decode("utf-8", "replace")


def look(mail):
    r = browse(JS + mail, "--window-size=1400,6000", "--dump-dom")
    return json.loads(html.unescape(re.search("<pre>@@(.*)@@</pre>", r, re.S).group(1)))


def colors(name, mail):
    from PIL import Image

    out = tempfile.mktemp(suffix=".png")
    browse(mail, "--window-size=900,1600", "--screenshot=" + out)
    im = Image.open(out).convert("RGB")
    im.load()
    os.remove(out)
    px = im.load()
    like = lambda a, b: all(abs(i - j) <= 8 for i, j in zip(a, b))
    spots = []
    for y in range(3, im.height - 3):
        for x in range(3, im.width - 3):
            c = px[x, y]
            # not halfway between two colors, but close to where another one begins
            if any(not like(c, px[x + a, y + b]) for a, b in ((3, 0), (-3, 0), (0, 3), (0, -3))):
                if sum(like(c, px[x + a, y + b]) for a in (-1, 0, 1) for b in (-1, 0, 1)) > 2:
                    spots.append((x, y, c))
    random.seed(name)
    return ["%d %d #%02x%02x%02x" % (x, y, *c) for x, y, c in sorted(random.sample(spots, min(150, len(spots))), key=lambda s: (s[1], s[0]))]


text = open(path, encoding="utf-8").read()
head, *cases = re.split(r"^(?=## )", text, flags=re.M)
only = sys.argv[2] if len(sys.argv) > 2 else ""


def case(c):
    name, mail = c.split("\n", 1)
    mail = re.sub(r"^= .*\n?", "", mail, flags=re.M).strip("\n")
    if only not in name:
        return c
    found = colors(name, mail) if name.startswith("## drawn") else look(mail)
    return "%s\n%s\n= %s\n\n" % (name, mail, " | ".join(found))


with ThreadPoolExecutor(8) as ex:
    done = list(ex.map(case, cases))
with open(path, "w", encoding="utf-8", newline="\n") as f:
    f.write(head + "".join(done).rstrip("\n") + "\n")
print(len(done), "mails")
