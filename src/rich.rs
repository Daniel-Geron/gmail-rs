//! How the text of a message being written looks: bold, fonts, colors, links, lists, alignment,
//! quotes and pictures.
//!
//! The text itself stays a plain `String` (what the text box edits). Next to it goes one
//! number per character: which styles it has, plus which link it belongs to. What belongs to a
//! whole line (alignment, indentation…) is on the newline that ends it; the last line, which
//! has none, has it in `end`. After every edit the numbers are lined up with the new text again
//! ([`Rich::edited`]).

use crate::html::{El, Node, escape};
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

pub const BOLD: u64 = 1;
pub const ITALIC: u64 = 2;
pub const UNDERLINE: u64 = 4;
pub const STRIKE: u64 = 8;
/// a character of a list item's "  • " or "  1. "
pub const LIST: u64 = 16;
/// which link it's in, from 1 (0: none)
const LINK: u64 = 0x7ff << LINK_SHIFT;
const LINK_SHIFT: u32 = 5;
/// index into [`FONTS`]
pub const FONT: u64 = 0xf << FONT_SHIFT;
pub const FONT_SHIFT: u32 = 16;
/// normal, small, large, huge
pub const SIZE: u64 = 3 << SIZE_SHIFT;
pub const SIZE_SHIFT: u32 = 20;
/// the color of the text and behind it: 0 (none), 1.. ([`PALETTE`]), 65.. (`Rich::colors`)
pub const COLOR: u64 = 0x7f << COLOR_SHIFT;
pub const COLOR_SHIFT: u32 = 22;
pub const BACK: u64 = 0x7f << BACK_SHIFT;
pub const BACK_SHIFT: u32 = 29;

/// of whole lines: 0 (as the text goes), left, center, right
pub const ALIGN: u64 = 3 << ALIGN_SHIFT;
pub const ALIGN_SHIFT: u32 = 36;
pub const LEFT: u64 = 1 << ALIGN_SHIFT;
pub const CENTER: u64 = 2 << ALIGN_SHIFT;
pub const RIGHT: u64 = 3 << ALIGN_SHIFT;
/// how far it's indented (0 to 7 steps); for a list item: how deep it is
pub const INDENT: u64 = 7 << INDENT_SHIFT;
pub const INDENT_SHIFT: u32 = 38;
/// a quote, with a line next to it, and how many of them are in each other (see [`quotes`])
pub const QUOTE: u64 = QUOTED | 7 << DEEPER_SHIFT;
pub const QUOTED: u64 = 1 << 41;
const DEEPER_SHIFT: u32 = 44;
/// its direction, where that isn't the one its letters have
pub const DIR: u64 = 3 << 42;
pub const LTR: u64 = 1 << 42;
pub const RTL: u64 = 2 << 42;
/// of the mail that's answered or forwarded, and not written here
pub const OLD: u64 = 1 << 47;

const TOGGLES: u64 = BOLD | ITALIC | UNDERLINE | STRIKE;
/// what typing goes on with
const STYLES: u64 = TOGGLES | FONT | SIZE | COLOR | BACK;
const LINE: u64 = ALIGN | INDENT | QUOTE | DIR | OLD;

/// The character a picture is in the text. Its link says which: see [`Picture`].
pub const PIC: char = '\u{fffc}';

/// Gmail's fonts: their names, and how mail asks for them.
pub const FONTS: [(&str, &str); 11] = [
    ("Sans Serif", "arial, sans-serif"),
    ("Serif", "times new roman, serif"),
    ("Fixed Width", "monospace"),
    ("Wide", "arial black, sans-serif"),
    ("Narrow", "arial narrow, sans-serif"),
    ("Comic Sans MS", "comic sans ms, sans-serif"),
    ("Garamond", "garamond, times new roman, serif"),
    ("Georgia", "georgia, serif"),
    ("Tahoma", "tahoma, sans-serif"),
    ("Trebuchet MS", "trebuchet ms, sans-serif"),
    ("Verdana", "verdana, sans-serif"),
];

/// Gmail's sizes: their names, `<font size>` and how big that is.
pub const SIZES: [(&str, u8, f32); 4] = [("Normal", 2, 13.0), ("Small", 1, 10.0), ("Large", 4, 18.0), ("Huge", 6, 32.0)];

/// Gmail's colors, eight in a row.
pub const PALETTE: [u32; 64] = [
    0x000000, 0x444444, 0x666666, 0x999999, 0xcccccc, 0xeeeeee, 0xf3f3f3, 0xffffff, //
    0xff0000, 0xff9900, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0x9900ff, 0xff00ff, //
    0xf4cccc, 0xfce5cd, 0xfff2cc, 0xd9ead3, 0xd0e0e3, 0xcfe2f3, 0xd9d2e9, 0xead1dc, //
    0xea9999, 0xf9cb9c, 0xffe599, 0xb6d7a8, 0xa2c4c9, 0x9fc5e8, 0xb4a7d6, 0xd5a6bd, //
    0xe06666, 0xf6b26b, 0xffd966, 0x93c47d, 0x76a5af, 0x6fa8dc, 0x8e7cc3, 0xc27ba0, //
    0xcc0000, 0xe69138, 0xf1c232, 0x6aa84f, 0x45818e, 0x3d85c6, 0x674ea7, 0xa64d79, //
    0x990000, 0xb45f06, 0xbf9000, 0x38761d, 0x134f5c, 0x0b5394, 0x351c75, 0x741b47, //
    0x660000, 0x783f04, 0x7f6000, 0x274e13, 0x0c343d, 0x073763, 0x20124d, 0x4c1130, //
];

/// The styles of a text, one entry per character.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rich {
    pub at: Vec<u64>,
    pub links: Vec<String>,
    /// styles switched on or off with nothing selected: what's typed next gets them
    pub typing: Option<u64>,
    /// how the last line is set (the others' is on their newlines)
    #[serde(default)]
    pub end: u64,
    /// colors that aren't Gmail's
    #[serde(default)]
    pub colors: Vec<u32>,
}

/// A picture in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub cid: String,
    /// how big it's shown
    pub w: u32,
    pub h: u32,
    pub name: String,
}

impl Picture {
    fn read(link: &str) -> Option<Picture> {
        let mut it = link.strip_prefix("cid:")?.splitn(4, '|');
        let cid = it.next()?.to_string();
        let mut n = || it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let (w, h) = (n(), n());
        Some(Picture { cid, w, h, name: it.next().unwrap_or("").to_string() })
    }

    fn link(&self) -> String {
        format!("cid:{}|{}|{}|{}", self.cid, self.w, self.h, self.name)
    }
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// Char ranges of the lines of `c` (without the newlines).
fn lines(c: &[char]) -> Vec<(usize, usize)> {
    let mut v = vec![];
    let mut start = 0;
    for (i, ch) in c.iter().enumerate() {
        if *ch == '\n' {
            v.push((start, i));
            start = i + 1;
        }
    }
    v.push((start, c.len()));
    v
}

/// Where the line with `i` in it ends.
fn line_end(c: &[char], i: usize) -> usize {
    (i..c.len()).find(|&k| c[k] == '\n').unwrap_or(c.len())
}

fn line_start(c: &[char], i: usize) -> usize {
    c[..i.min(c.len())].iter().rposition(|x| *x == '\n').map_or(0, |p| p + 1)
}

/// How many characters at the start of the line are its list marker, and whether it's numbered.
fn marker(c: &[char], at: &[u64], (a, b): (usize, usize)) -> Option<(usize, bool)> {
    let n = (a..b).take_while(|&i| at[i] & LIST != 0).count();
    if n == 0 {
        return None;
    }
    let s: String = c[a..a + n].iter().collect();
    if (0..3).any(|l| s == label(false, l, 0)) {
        return Some((n, false));
    }
    let num = s.strip_prefix("  ").and_then(|s| s.strip_suffix(". "))?;
    (!num.is_empty() && num.chars().all(|x| x.is_ascii_digit())).then_some((n, true))
}

/// What's before a list item, by how deep it is.
fn label(numbered: bool, level: usize, k: usize) -> String {
    if numbered { format!("  {k}. ") } else { format!("  {} ", ['•', '◦', '▪'][level.min(2)]) }
}

/// The number in a numbered item's marker.
fn number(marker: &[char]) -> usize {
    marker.iter().filter_map(|c| c.to_digit(10)).fold(0, |n: usize, d| n.saturating_mul(10).saturating_add(d as usize))
}

fn level(bits: u64) -> usize {
    ((bits & INDENT) >> INDENT_SHIFT) as usize
}

/// How many quotes a line is in.
pub fn quotes(bits: u64) -> usize {
    (bits >> 41 & 1 | (bits >> DEEPER_SHIFT & 7) << 1) as usize
}

/// The setting of a line in so many quotes.
fn quoted(n: usize) -> u64 {
    let n = n.min(15) as u64;
    (n & 1) << 41 | (n >> 1) << DEEPER_SHIFT
}

/// What text typed at `i` looks like: as what's before it, or at the start of a line as what's
/// after it; on an empty line as the line itself.
fn continued(c: &[char], at: &[u64], i: usize) -> u64 {
    let text = |k: usize| c.get(k).is_some_and(|x| *x != '\n' && *x != PIC) && at[k] & LIST == 0;
    let near = match i.checked_sub(1) {
        Some(k) if text(k) => at[k],
        _ if text(i) => at[i],
        _ if i < c.len() && c[i] == '\n' => at[i],
        Some(k) if c[k] == '\n' => at[k],
        _ => 0,
    };
    near & STYLES
}

/// How a changed text is lined up with the one before.
struct Fit {
    head: usize,
    tail: usize,
}

fn fit(o: &[char], n: &[char], cursor: Option<usize>) -> Fit {
    let most = o.len().min(n.len());
    let ends = |after: usize| {
        let tail = (0..after.min(most)).take_while(|&k| o[o.len() - 1 - k] == n[n.len() - 1 - k]).count();
        (tail, (0..most - tail).take_while(|&k| o[k] == n[k]).count())
    };
    let (mut tail, mut head) = ends(most);
    if let Some(c) = cursor {
        // the cursor may also be elsewhere (after undo): only if it explains as much
        let (t, h) = ends(n.len().saturating_sub(c));
        if t + h >= tail + head {
            (tail, head) = (t, h);
        }
    }
    Fit { head, tail }
}

impl Rich {
    fn link_no(&self, i: usize) -> usize {
        self.at.get(i).map_or(0, |a| ((a & LINK) >> LINK_SHIFT) as usize)
    }

    /// Where the link at character `i` goes.
    pub fn link_at(&self, i: usize) -> Option<&str> {
        self.links.get(self.link_no(i).checked_sub(1)?).map(|s| s.as_str()).filter(|l| !l.starts_with("cid:"))
    }

    pub fn picture_at(&self, i: usize) -> Option<Picture> {
        Picture::read(self.links.get(self.link_no(i).checked_sub(1)?)?)
    }

    /// The pictures in the text and where they are.
    pub fn pictures(&self, text: &str) -> Vec<(usize, Picture)> {
        text.chars().enumerate().filter(|(_, c)| *c == PIC).filter_map(|(i, _)| Some((i, self.picture_at(i)?))).collect()
    }

    pub fn is_plain(&self) -> bool {
        self.end == 0 && self.at.iter().all(|a| *a == 0)
    }

    /// The color of an index in [`COLOR`] or [`BACK`].
    pub fn color(&self, k: u64) -> Option<u32> {
        match k as usize {
            0 => None,
            k if k <= PALETTE.len() => Some(PALETTE[k - 1]),
            k => self.colors.get(k - PALETTE.len() - 1).copied(),
        }
    }

    /// The index of a color (0 if there are too many others already).
    fn color_no(&mut self, rgb: u32) -> u64 {
        if let Some(k) = PALETTE.iter().position(|p| *p == rgb) {
            return k as u64 + 1;
        }
        let k = self.colors.iter().position(|p| *p == rgb).unwrap_or_else(|| {
            self.colors.push(rgb);
            self.colors.len() - 1
        });
        if k + PALETTE.len() + 1 <= 0x7f { (k + PALETTE.len() + 1) as u64 } else { 0 }
    }

    /// What the line that ends at `b` has as a whole.
    fn holds(&self, b: usize) -> u64 {
        self.at.get(b).copied().unwrap_or(self.end) & LINE
    }

    fn hold(&mut self, b: usize, mask: u64, bits: u64) {
        let x = self.at.get_mut(b).unwrap_or(&mut self.end);
        *x = *x & !mask | bits;
    }

    /// How the line with character `i` in it is set.
    pub fn line_at(&self, text: &str, i: usize) -> u64 {
        let n = text.chars().skip(i).take_while(|c| *c != '\n').count();
        self.holds(i + n)
    }

    /// The numbers for `new` (and its `end`), given that they fit `old`. `cursor`: where the
    /// cursor is now (the end of what was typed), which settles where in "aaa" an "a" was added.
    pub fn mapped(&self, old: &str, new: &str, cursor: Option<usize>) -> (Vec<u64>, u64) {
        let (at, end, _) = self.map(old, new, cursor);
        (at, end)
    }

    /// ... and which characters are new.
    fn map(&self, old: &str, new: &str, cursor: Option<usize>) -> (Vec<u64>, u64, (usize, usize)) {
        let (o, n) = (chars(old), chars(new));
        let mut at = self.at.clone();
        at.resize(o.len(), 0);
        if o == n {
            return (at, self.end, (0, 0));
        }
        let Fit { head, tail } = fit(&o, &n, cursor);
        let (added, gone) = (n.len() - tail - head, o.len() - tail - head);
        // what replaces something looks like it
        let style = self.typing.unwrap_or_else(|| if gone > 0 && o[head] != '\n' && o[head] != PIC && at[head] & LIST == 0 { at[head] & STYLES } else { continued(&o, &at, head) });
        // typing inside a link keeps it one link
        let inside = head > 0 && head < o.len() && at[head] & LINK != 0 && at[head - 1] & LINK == at[head] & LINK && o[head] != PIC;
        let link = if inside { at[head] & LINK } else { 0 };
        let this = line_end(&o, head);
        let line = at.get(this).copied().unwrap_or(self.end) & LINE;
        let mut out = at[..head].to_vec();
        out.extend(n[head..head + added].iter().map(|c| if *c == '\n' { style | line } else { style | link }));
        out.extend_from_slice(&at[o.len() - tail..]);
        let mut end = self.end;
        // lines became one: it stays as the first of them was, unless there was nothing on that
        if this < head + gone && line_start(&o, head) < this {
            let b = line_end(&n, head + added);
            let x = out.get_mut(b).unwrap_or(&mut end);
            *x = *x & !LINE | line;
        }
        (out, end, (head, head + added))
    }

    /// A line that's new from its start (`from`) to its end is written here, wherever it is. (In
    /// a quote it's part of that, as its line says.)
    fn claim(&mut self, c: &[char], (from, to): (usize, usize)) {
        let mut a = line_start(c, from);
        while a <= to {
            let b = line_end(c, a);
            let bits = self.holds(b);
            if a >= from && b <= to && bits & OLD != 0 && bits & QUOTE == 0 {
                self.hold(b, OLD, 0);
            }
            a = b + 1;
        }
    }

    pub fn edited(&mut self, old: &str, text: &mut String, cursor: Option<usize>) -> Option<usize> {
        self.changed(old, text, cursor, false)
    }

    /// Call after the text box changed `text` (it was `old`). Keeps the styles on their
    /// characters, continues lists on Enter, and renumbers them. `soft`: that was Shift+Enter,
    /// which stays in a quote. Returns the new cursor if it had to move.
    pub fn changed(&mut self, old: &str, text: &mut String, cursor: Option<usize>, soft: bool) -> Option<usize> {
        if old == text {
            return None;
        }
        let enter = cursor.is_some_and(|c| {
            let (o, n) = (old.chars().count(), text.chars().count());
            n == o + 1 && c > 0 && text.chars().nth(c - 1) == Some('\n')
        });
        let new;
        (self.at, self.end, new) = self.map(old, text, cursor);
        if text.is_empty() {
            self.links.clear();
            self.colors.clear();
            self.end &= !(QUOTE | OLD);
        }
        let typed = cursor.filter(|_| text.chars().count() > old.chars().count());
        if typed.is_some() && !enter {
            self.typing = None;
        }
        let lost = |r: &Rich, c: &[char]| c.iter().enumerate().position(|(i, x)| *x == PIC && r.picture_at(i).is_none());
        let inside = self.end & (QUOTE | OLD) != 0 || self.at.iter().any(|a| a & (LIST | QUOTE | OLD) != 0);
        if !inside && !text.contains(PIC) {
            return None;
        }
        let mut c = chars(text);
        let mut cur = cursor.unwrap_or(0);
        self.claim(&c, new);
        // a picture's character that came from somewhere else has no picture
        while let Some(i) = lost(self, &c) {
            c.remove(i);
            self.at.remove(i);
            cur -= usize::from(cur > i);
        }
        if enter && (soft || !self.split(&mut c, &mut cur)) {
            let nl = cur - 1;
            let start = line_start(&c, nl);
            if let Some((n, _)) = marker(&c, &self.at, (start, nl)) {
                if start + n == nl {
                    // Enter on an empty item: one step out, or the end of the list
                    let deep = level(self.at[nl]);
                    c.remove(nl);
                    self.at.remove(nl);
                    cur = nl;
                    if deep > 0 {
                        self.hold(line_end(&c, nl), INDENT, (deep as u64 - 1) << INDENT_SHIFT);
                    } else {
                        c.drain(start..nl);
                        self.at.drain(start..nl);
                        cur = start;
                    }
                } else {
                    let m: Vec<char> = c[start..start + n].to_vec();
                    self.at.splice(cur..cur, std::iter::repeat_n(LIST, n));
                    c.splice(cur..cur, m);
                    cur += n;
                }
            }
        }
        self.tidy(&mut c, &mut cur);
        *text = c.into_iter().collect();
        cursor.filter(|k| *k != cur).map(|_| cur)
    }

    /// Enter in a quote: the new line is outside of it, between what was before the cursor and
    /// what's after it, as in Gmail. Returns whether it was one.
    fn split(&mut self, c: &mut Vec<char>, cur: &mut usize) -> bool {
        let nl = *cur - 1;
        let start = line_start(c, nl);
        let bits = self.holds(line_end(c, *cur));
        let n = marker(c, &self.at, (start, nl)).map_or(0, |m| m.0);
        // (a list in a quote that's written here goes on, as lists do)
        if bits & QUOTE == 0 || bits & OLD == 0 && n > 0 {
            return false;
        }
        let (above, below) = (start + n < nl, *cur < line_end(c, *cur));
        let bullet: Vec<char> = c[start..start + n].to_vec();
        if above && below {
            c.splice(*cur..*cur, ['\n'].into_iter().chain(bullet));
            self.at.splice(*cur..*cur, [0].into_iter().chain(std::iter::repeat_n(LIST, n)));
        } else if below {
            // (nothing is left above it: the line with nothing on it is the new one)
            c.splice(start..=nl, ['\n'].into_iter().chain(bullet));
            self.at.splice(start..=nl, [0].into_iter().chain(std::iter::repeat_n(LIST, n)));
            *cur = start;
        } else if !above {
            // Enter on a line with nothing on it takes that out
            c.drain(start..=nl);
            self.at.drain(start..=nl);
            *cur = start;
        }
        if let Some(x) = cur.checked_sub(1).and_then(|k| self.at.get_mut(k)) {
            *x &= !STYLES;
        }
        *self.at.get_mut(line_end(c, *cur)).unwrap_or(&mut self.end) = 0;
        self.typing = None;
        true
    }

    /// Drops list markers that were cut into, and counts numbered lists from 1.
    fn tidy(&mut self, c: &mut Vec<char>, cur: &mut usize) {
        // the lists that are open, by depth: numbered, and how many items so far
        let mut open: Vec<(bool, usize)> = vec![];
        let mut a = 0;
        loop {
            let mut b = line_end(c, a);
            let lead = (a..b).take_while(|&j| self.at[j] & LIST != 0).count();
            for x in self.at[a + lead..].iter_mut().take(b + 1 - a - lead) {
                *x &= !LIST;
            }
            let deep = level(self.holds(b));
            match marker(c, &self.at, (a, b)) {
                Some((n, numbered)) => {
                    open.truncate(deep + 1);
                    open.resize(deep + 1, (numbered, 0));
                    if open[deep].0 != numbered {
                        open[deep] = (numbered, 0);
                    }
                    if numbered && open[deep].1 == 0 && self.holds(b) & OLD != 0 {
                        // (an answer between two items doesn't change what's asked in the second)
                        open[deep].1 = number(&c[a..a + n]).saturating_sub(1);
                    }
                    open[deep].1 += 1;
                    let want = chars(&label(numbered, deep, open[deep].1));
                    if c[a..a + n] != want[..] {
                        self.swap(c, cur, a, n, &want);
                        b = b + want.len() - n;
                    }
                }
                None => {
                    open.clear();
                    if lead > 0 {
                        self.swap(c, cur, a, lead, &[]);
                        b -= lead;
                    }
                }
            }
            if b >= c.len() {
                return;
            }
            a = b + 1;
        }
    }

    /// Replaces `n` characters at `a` with the marker `with`.
    fn swap(&mut self, c: &mut Vec<char>, cur: &mut usize, a: usize, n: usize, with: &[char]) {
        c.splice(a..a + n, with.iter().copied());
        self.at.splice(a..a + n, std::iter::repeat_n(LIST, with.len()));
        if *cur >= a + n {
            *cur = *cur + with.len() - n;
        } else if *cur > a {
            *cur = a + with.len();
        }
    }

    fn within(&self, sel: (usize, usize)) -> (usize, usize) {
        (sel.0.min(self.at.len()), sel.1.min(self.at.len()))
    }

    /// Switches a style on or off for the selected characters, or for what's typed next.
    pub fn toggle(&mut self, text: &str, style: u64, sel: (usize, usize)) {
        let on = self.active(text, sel) & style != style;
        self.set(text, sel, style, if on { style } else { 0 });
    }

    /// Gives the selected characters (or what's typed next) the style `bits`, in place of what
    /// they have of `mask`.
    pub fn set(&mut self, text: &str, sel: (usize, usize), mask: u64, bits: u64) {
        let c = chars(text);
        self.at.resize(c.len(), 0);
        let (a, b) = self.within(sel);
        if a >= b {
            self.typing = Some(self.style_at(text, a) & !mask | bits);
            return;
        }
        for x in self.at[a..b].iter_mut().filter(|x| **x & LIST == 0) {
            *x = *x & !mask | bits;
        }
    }

    /// The styles at a cursor (what typing there gives).
    pub fn style_at(&self, text: &str, i: usize) -> u64 {
        self.typing.unwrap_or_else(|| {
            let c = chars(text);
            let mut at = self.at.clone();
            at.resize(c.len(), 0);
            continued(&c, &at, i.min(c.len()))
        })
    }

    /// The styles the toolbar shows: what all that's selected has, and the font, size and
    /// colors at its start.
    pub fn active(&self, text: &str, sel: (usize, usize)) -> u64 {
        let (a, b) = self.within(sel);
        if a >= b {
            return self.style_at(text, a);
        }
        let mut picked = text.chars().zip(&self.at).skip(a).take(b - a).filter(|(c, x)| *c != '\n' && **x & LIST == 0).map(|(_, x)| *x & STYLES);
        let Some(first) = picked.next() else { return self.style_at(text, a) };
        picked.fold(first, |m, x| m & (x | !TOGGLES))
    }

    /// Takes every style and link off the selection.
    pub fn clear(&mut self, text: &str, sel: (usize, usize)) {
        self.at.resize(text.chars().count(), 0);
        let (a, b) = self.within(sel);
        for (x, c) in self.at[a..b].iter_mut().zip(text.chars().skip(a)) {
            *x &= if c == PIC { !STYLES } else { LIST | LINE };
        }
        if a >= b {
            self.typing = Some(0);
        }
    }

    /// Sets how the selected lines are aligned, which way they go, or whether they're a quote.
    pub fn set_lines(&mut self, text: &str, sel: (usize, usize), mask: u64, bits: u64) {
        let c = chars(text);
        self.at.resize(c.len(), 0);
        for (_, b) in lines(&c).into_iter().filter(|l| l.0 <= sel.1 && l.1 >= sel.0) {
            self.hold(b, mask, bits);
        }
    }

    /// Moves the selected lines in (1) or out (-1). A list item that's all the way out stops
    /// being one. Returns the new selection.
    pub fn indent(&mut self, text: &mut String, sel: (usize, usize), by: i32) -> (usize, usize) {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (mut s, mut e) = self.within(sel);
        let picked: Vec<usize> = lines(&c).iter().enumerate().filter(|(_, l)| l.0 <= e && l.1 >= s).map(|(i, _)| i).collect();
        for i in picked {
            let l = lines(&c)[i];
            let deep = level(self.holds(l.1)) as i32;
            match marker(&c, &self.at, l) {
                Some((n, _)) if deep + by < 0 => {
                    let mut to = s;
                    self.swap(&mut c, &mut e, l.0, n, &[]);
                    if to >= l.0 + n {
                        to -= n;
                    } else if to > l.0 {
                        to = l.0;
                    }
                    s = to;
                }
                // (a quote is one step, too, and what's in none any more is written here)
                None if deep + by < 0 && self.holds(l.1) & QUOTE != 0 => match quotes(self.holds(l.1)) - 1 {
                    0 => self.hold(l.1, QUOTE | OLD, 0),
                    n => self.hold(l.1, QUOTE, quoted(n)),
                },
                _ => self.hold(l.1, INDENT, ((deep + by).clamp(0, 7) as u64) << INDENT_SHIFT),
            }
        }
        self.settle(text, c, (s, e))
    }

    /// Tidies up after a change to whole lines. Returns the selection after it.
    fn settle(&mut self, text: &mut String, mut c: Vec<char>, sel: (usize, usize)) -> (usize, usize) {
        // (the markers' lengths may change under both its ends)
        let before = (c.clone(), self.clone());
        let (mut s, mut e) = sel;
        self.tidy(&mut c, &mut e);
        let (mut c2, mut r2) = before;
        r2.tidy(&mut c2, &mut s);
        *text = c.into_iter().collect();
        (s.min(e), e)
    }

    /// The whole link around `i`: (start, end, address).
    pub fn link_span(&self, i: usize) -> Option<(usize, usize, String)> {
        let i = if self.link_at(i).is_some() { i } else { i.checked_sub(1)? };
        let url = self.link_at(i)?.to_string();
        let k = self.link_no(i);
        let a = (0..=i).rev().take_while(|&j| self.link_no(j) == k).last()?;
        let b = (i..self.at.len()).take_while(|&j| self.link_no(j) == k).last()? + 1;
        Some((a, b, url))
    }

    /// The number for a new link (0: there are too many already). A picture that's in the text
    /// twice is one picture, but two links next to each other stay two.
    fn add_link(&mut self, url: String) -> u64 {
        if let Some(k) = self.links.iter().position(|l| *l == url && url.starts_with("cid:")) {
            return k as u64 + 1;
        }
        if self.links.len() >= 0x7ff {
            return 0;
        }
        self.links.push(url);
        self.links.len() as u64
    }

    /// Puts `label`, linked to `url`, in place of the characters `sel` (no url: just the text).
    /// Returns the cursor after it.
    pub fn set_link(&mut self, text: &mut String, sel: (usize, usize), label: &str, url: &str) -> usize {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (a, b) = self.within(sel);
        let style = if a < b { self.at[a] & STYLES } else { self.style_at(text, a) };
        let k = if url.is_empty() { 0 } else { self.add_link(url.to_string()) };
        let l = chars(&label.replace('\n', " "));
        self.at.splice(a..b, std::iter::repeat_n(style | k << LINK_SHIFT, l.len()));
        let end = a + l.len();
        c.splice(a..b, l);
        *text = c.into_iter().collect();
        end
    }

    /// Puts a picture in place of the characters `sel`. Returns the cursor after it.
    pub fn set_picture(&mut self, text: &mut String, sel: (usize, usize), p: &Picture) -> usize {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (a, b) = self.within(sel);
        let k = self.add_link(p.link());
        self.at.splice(a..b, [k << LINK_SHIFT]);
        c.splice(a..b, [PIC]);
        *text = c.into_iter().collect();
        a + 1
    }

    /// A part of the text with its styles.
    pub fn slice(&self, text: &str, sel: (usize, usize)) -> (String, Rich) {
        let c = chars(text);
        let mut at = self.at.clone();
        at.resize(c.len(), 0);
        let b = sel.1.min(c.len());
        let a = sel.0.min(b);
        let picked = &c[a..b];
        // (of a part of one line only the text counts, not how the line is set)
        let end = if picked.contains(&'\n') { self.line_at(text, b) } else { 0 };
        let mut r = Rich { end, colors: self.colors.clone(), ..Default::default() };
        let mut own: Vec<(u64, u64)> = vec![];
        for x in &at[a..b] {
            let k = (x & LINK) >> LINK_SHIFT;
            let to = match own.iter().find(|o| o.0 == k) {
                _ if k == 0 => 0,
                Some(o) => o.1,
                None => {
                    let to = self.links.get(k as usize - 1).map_or(0, |l| r.add_link(l.clone()));
                    own.push((k, to));
                    to
                }
            };
            r.at.push(x & !LINK | to << LINK_SHIFT);
        }
        (picked.iter().collect(), r)
    }

    /// Where the mail that's answered begins, if it's part of the text.
    pub fn old_from(&self, text: &str) -> Option<usize> {
        let first = self.at.iter().position(|a| a & OLD != 0);
        if first.is_none() && self.end & OLD == 0 {
            return None;
        }
        // (it's on the line's end)
        let before = text.chars().take(first.unwrap_or(usize::MAX)).enumerate();
        Some(before.filter(|(_, c)| *c == '\n').last().map_or(0, |(i, _)| i + 1))
    }

    /// A number for a part of the text with its looks: the same for the same, whatever number its
    /// links and colors have.
    pub fn print(&self, text: &str, from: usize, to: usize) -> u64 {
        let mut h = DefaultHasher::new();
        for (i, c) in text.chars().enumerate().take(to).skip(from) {
            let x = self.at.get(i).copied().unwrap_or(0);
            let link = self.link_no(i).checked_sub(1).and_then(|k| self.links.get(k));
            (c, x & !(LINK | COLOR | BACK), link, self.color((x & COLOR) >> COLOR_SHIFT), self.color((x & BACK) >> BACK_SHIFT)).hash(&mut h);
        }
        self.line_at(text, to).hash(&mut h);
        h.finish()
    }

    /// Takes all the looks away: what's left is the text, with ">" before quotes. Whose the lines
    /// are stays.
    pub fn flatten(&mut self, text: &mut String) {
        let whose: Vec<u64> = lines(&chars(text)).into_iter().map(|l| self.holds(l.1) & OLD).collect();
        *text = self.plain(text);
        let mut line = 0;
        let at = text.chars().map(|c| {
            line += usize::from(c == '\n');
            if c == '\n' { whose.get(line - 1).copied().unwrap_or(0) } else { 0 }
        });
        *self = Rich { at: at.collect(), end: whose.last().copied().unwrap_or(0), ..Default::default() };
    }

    /// The lines from the character `from` on that are written here, and not in that mail.
    pub fn own_lines(&self, text: &str, from: usize) -> Vec<(usize, usize)> {
        lines(&chars(text)).into_iter().filter(|l| l.0 >= from && self.holds(l.1) & OLD == 0).collect()
    }

    /// Everything is of the mail that's answered.
    pub fn make_old(&mut self, text: &str) {
        self.at.resize(text.chars().count(), 0);
        self.at.iter_mut().zip(text.chars()).filter(|(_, c)| *c == '\n').for_each(|(x, _)| *x |= OLD);
        self.end |= OLD;
    }

    /// Nothing is.
    pub fn make_own(&mut self) {
        self.at.iter_mut().for_each(|x| *x &= !OLD);
        self.end &= !OLD;
    }

    /// Whole lines from `from` to `to`, set as they are.
    pub fn part(&self, text: &str, from: usize, to: usize) -> (String, Rich) {
        let (s, mut r) = self.slice(text, (from, to));
        r.end = self.line_at(text, to);
        (s, r)
    }

    /// Puts another text under this one, with an empty line between them or without. Both stay as
    /// they are.
    pub fn append(&mut self, text: &mut String, add: &str, other: &Rich, gap: bool) {
        self.at.resize(text.chars().count(), 0);
        self.at.push(self.end);
        text.push('\n');
        if gap {
            self.at.push(0);
            text.push('\n');
        }
        let mut bits = self.taken(other);
        bits.resize(add.chars().count(), 0);
        self.at.extend(bits);
        text.push_str(add);
        self.end = other.end;
    }

    /// Leaves only the first `n` characters, which are whole lines.
    pub fn cut(&mut self, text: &mut String, n: usize) {
        self.at.resize(text.chars().count(), 0);
        self.end = self.line_at(text, n);
        self.at.truncate(n);
        *text = text.chars().take(n).collect();
    }

    /// The numbers of another text's characters, with links and colors as they're counted here.
    fn taken(&mut self, other: &Rich) -> Vec<u64> {
        let links: Vec<u64> = other.links.iter().map(|l| self.add_link(l.clone())).collect();
        let colors: Vec<u64> = other.colors.iter().map(|x| self.color_no(*x)).collect();
        let own = |k: u64| if k as usize > PALETTE.len() { colors.get(k as usize - PALETTE.len() - 1).copied().unwrap_or(0) } else { k };
        other
            .at
            .iter()
            .map(|x| {
                let link = ((x & LINK) >> LINK_SHIFT) as usize;
                let link = link.checked_sub(1).and_then(|k| links.get(k).copied()).unwrap_or(0);
                x & !(LINK | COLOR | BACK) | link << LINK_SHIFT | own((x & COLOR) >> COLOR_SHIFT) << COLOR_SHIFT | own((x & BACK) >> BACK_SHIFT) << BACK_SHIFT
            })
            .collect()
    }

    /// Puts `add` (with its own styles and links, `other`) in place of the characters `sel` of
    /// `text`. Returns where it ends.
    pub fn insert(&mut self, text: &mut String, sel: (usize, usize), add: &str, other: &Rich) -> usize {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (a, b) = self.within(sel);
        if a < b {
            // (what's left of the lines it takes out is one line, as after deleting them)
            let old = std::mem::take(text);
            c.drain(a..b);
            *text = c.iter().collect();
            let typing = self.typing.take();
            (self.at, self.end) = self.mapped(&old, text, Some(a));
            self.typing = typing;
        }
        let mut new = chars(add);
        let mut bits = self.taken(other);
        bits.resize(new.len(), 0);
        if line_start(&c, a) < a {
            // the first item of a list goes on in the line it's put into
            let n = bits.iter().take_while(|x| **x & LIST != 0).count();
            new.drain(..n);
            bits.drain(..n);
        }
        let (start, stop) = (line_start(&c, a), line_end(&c, a));
        // what's put into a quote is in it
        let into = self.holds(stop) & (QUOTE | OLD);
        let inside = |x: u64| if into == 0 { x } else { x & !QUOTE | quoted(quotes(x) + quotes(into)) | into & OLD };
        bits.iter_mut().zip(&new).filter(|(_, c)| **c == '\n').for_each(|(x, _)| *x = inside(*x));
        if let Some(k) = new.iter().position(|x| *x == '\n') {
            // the line it starts on stays how it is, and so does what comes after it
            if start < a {
                bits[k] = bits[k] & !LINE | self.holds(stop);
            }
            if stop == a {
                let end = inside(other.end);
                self.hold(stop, LINE, if start < a || end != 0 { end } else { self.holds(stop) });
            }
        }
        self.at.splice(a..a, bits);
        c.splice(a..a, new.iter().copied());
        let mut cur = a + new.len();
        self.claim(&c, (a, cur));
        self.tidy(&mut c, &mut cur);
        *text = c.into_iter().collect();
        cur
    }

    /// Makes the selected lines a list, or plain lines again. Returns the new selection.
    pub fn toggle_list(&mut self, text: &mut String, sel: (usize, usize), numbered: bool) -> (usize, usize) {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (mut s, mut e) = self.within(sel);
        let hit = |l: &(usize, usize), s: usize, e: usize| l.0 <= e && l.1 >= s;
        let all = self.is_list(text, sel) == Some(numbered);
        let picked: Vec<usize> = lines(&c).iter().enumerate().filter(|(_, l)| hit(l, s, e)).map(|(i, _)| i).collect();
        for i in picked {
            let l = lines(&c)[i];
            let want = chars(&if all { String::new() } else { label(numbered, level(self.holds(l.1)), 1) });
            let n = marker(&c, &self.at, l).map_or(0, |m| m.0);
            let mut other = e;
            self.swap(&mut c, &mut other, l.0, n, &want);
            let mut first = s;
            if first >= l.0 + n {
                first = first + want.len() - n;
            }
            (s, e) = (first, other.max(first));
        }
        self.settle(text, c, (s, e))
    }

    /// Whether all the selected lines are list items of one kind: numbered (true) or not.
    pub fn is_list(&self, text: &str, sel: (usize, usize)) -> Option<bool> {
        let c = chars(text);
        let mut at = self.at.clone();
        at.resize(c.len(), 0);
        let mut kinds = lines(&c).into_iter().filter(|l| l.0 <= sel.1 && l.1 >= sel.0).map(|l| marker(&c, &at, l).map(|m| m.1));
        let first = kinds.next().flatten()?;
        kinds.all(|k| k == Some(first)).then_some(first)
    }

    /// The text as Gmail's composer would write it.
    pub fn html(&self, text: &str) -> String {
        /// what lines are in (quotes and indents: from the right?)
        #[derive(Clone, Copy, PartialEq)]
        enum In {
            /// the mail that's answered, and the lines above it that say whose it is
            Old,
            Head(bool),
            Quote(bool),
            Indent(bool),
            List(bool),
        }
        let open = |w: In| match w {
            In::Old => "<div class=\"gmail_quote gmail_quote_container\">",
            In::Head(false) => "<div dir=\"ltr\" class=\"gmail_attr\">",
            In::Head(true) => "<div dir=\"rtl\" class=\"gmail_attr\">",
            In::Quote(false) => "<blockquote class=\"gmail_quote\" style=\"margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex\">",
            In::Quote(true) => "<blockquote class=\"gmail_quote\" style=\"margin:0px 0.8ex 0px 0px;border-right:1px solid rgb(204,204,204);padding-right:1ex\">",
            In::Indent(false) => "<blockquote style=\"margin:0px 0px 0px 40px;border:none;padding:0px\">",
            In::Indent(true) => "<blockquote style=\"margin:0px 40px 0px 0px;border:none;padding:0px\">",
            In::List(true) => "<ol>",
            In::List(false) => "<ul>",
        };
        let close = |w: In| match w {
            In::Old | In::Head(_) => "</div>",
            In::Quote(_) | In::Indent(_) => "</blockquote>",
            In::List(true) => "</ol>",
            In::List(false) => "</ul>",
        };
        let c = chars(text);
        let mut at = self.at.clone();
        at.resize(c.len(), 0);
        let mut out = String::new();
        let mut inside: Vec<In> = vec![];
        // the head of the mail that's answered: which way it goes, until a line that isn't in it
        let mut head = None;
        let mut had = false;
        for ((a, b), rtl) in lines(&c).into_iter().zip(self.directions(text)) {
            let bits = self.holds(b);
            let m = marker(&c, &at, (a, b));
            let mut want = vec![];
            if bits & OLD != 0 {
                want.push(In::Old);
                let first = !std::mem::replace(&mut had, true);
                head = head.or(first.then_some(rtl)).filter(|_| bits & QUOTE == 0 && !c[a..b].iter().all(|x| x.is_whitespace()));
                want.extend(head.map(In::Head));
            } else {
                head = None;
            }
            want.extend(std::iter::repeat_n(In::Quote(rtl), quotes(bits)));
            match m {
                Some((_, numbered)) => {
                    for k in 0..=level(bits) {
                        // (a deeper item goes into whatever list is open around it)
                        let around = inside.get(want.len()).copied().filter(|w| k < level(bits) && matches!(w, In::List(_)));
                        want.push(around.unwrap_or(In::List(numbered)));
                    }
                }
                None => want.extend(std::iter::repeat_n(In::Indent(rtl), level(bits))),
            }
            let same = inside.iter().zip(&want).take_while(|(x, y)| x == y).count();
            inside.drain(same..).rev().for_each(|w| out.push_str(close(w)));
            for (k, w) in want.iter().enumerate().skip(same) {
                // (one that goes on after an answer goes on counting)
                let first = m.filter(|_| k + 1 == want.len() && *w == In::List(true)).map_or(1, |m| number(&c[a..a + m.0]));
                if first > 1 { out.push_str(&format!("<ol start=\"{first}\">")) } else { out.push_str(open(*w)) }
            }
            inside = want;
            let a = a + m.map_or(0, |m| m.0);
            let line: String = c[a..b].iter().collect();
            let dir = match bits & DIR {
                _ if rtl => " dir=\"rtl\"",
                LTR => " dir=\"ltr\"",
                _ => "",
            };
            let align = match bits & ALIGN {
                LEFT => "text-align:left",
                CENTER => "text-align:center",
                RIGHT => "text-align:right",
                _ => "",
            };
            let inner = if line.trim().is_empty() { "<br>".to_string() } else { self.line(&c[a..b], &at[a..b]) };
            match m {
                Some(_) => out.push_str(&format!("<li{dir} style=\"margin-left:15px{}{align}\">{inner}</li>", if align.is_empty() { "" } else { ";" })),
                None if align.is_empty() => out.push_str(&format!("<div{dir}>{inner}</div>")),
                None => out.push_str(&format!("<div{dir} style=\"{align}\">{inner}</div>")),
            }
        }
        inside.drain(..).rev().for_each(|w| out.push_str(close(w)));
        out
    }

    /// Which of the lines go right to left.
    pub fn directions(&self, text: &str) -> Vec<bool> {
        let ends: Vec<usize> = lines(&chars(text)).into_iter().map(|l| l.1).collect();
        crate::edit::directions(text, |i| match self.holds(ends[i]) & DIR {
            0 => None,
            d => Some(d == RTL),
        })
    }

    fn line(&self, c: &[char], at: &[u64]) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < c.len() {
            let a = at[i] & !(LIST | LINE);
            let link = self.links.get((((a & LINK) >> LINK_SHIFT) as usize).wrapping_sub(1));
            if c[i] == PIC {
                if let Some(p) = link.and_then(|l| Picture::read(l)) {
                    let size: String = [("width", p.w), ("height", p.h)].iter().filter(|s| s.1 > 0).map(|(k, n)| format!(" {k}=\"{n}\"")).collect();
                    out.push_str(&format!("<img src=\"cid:{}\" alt=\"{}\"{size}>", escape(&p.cid), escape(&p.name)));
                }
                i += 1;
                continue;
            }
            let n = (i..c.len()).take_while(|&k| at[k] & !(LIST | LINE) == a && c[k] != PIC).count();
            let s: String = c[i..i + n].iter().collect();
            let mut h = match link {
                Some(u) => format!("<a href=\"{}\">{}</a>", escape(u), crate::mime::spaces_html(&s, i == 0)),
                None => crate::mime::line_html(&s, i == 0),
            };
            for (bit, tag) in [(STRIKE, "strike"), (UNDERLINE, "u"), (ITALIC, "i"), (BOLD, "b")] {
                if a & bit != 0 {
                    h = format!("<{tag}>{h}</{tag}>");
                }
            }
            if let Some(b) = self.color((a & BACK) >> BACK_SHIFT) {
                h = format!("<span style=\"background-color:#{b:06x}\">{h}</span>");
            }
            let mut font = String::new();
            if a & SIZE != 0 {
                font += &format!(" size=\"{}\"", SIZES[((a & SIZE) >> SIZE_SHIFT) as usize].1);
            }
            if let Some(f) = self.color((a & COLOR) >> COLOR_SHIFT) {
                font += &format!(" color=\"#{f:06x}\"");
            }
            if a & FONT != 0 {
                font += &format!(" face=\"{}\"", FONTS.get(((a & FONT) >> FONT_SHIFT) as usize).unwrap_or(&FONTS[0]).1);
            }
            if !font.is_empty() {
                h = format!("<font{font}>{h}</font>");
            }
            out.push_str(&h);
            i += n;
        }
        out
    }

    /// The text for mail programs that show no HTML, the way Gmail writes it: links get their
    /// address after them, list items a dash or their number.
    pub fn plain(&self, text: &str) -> String {
        if self.is_plain() {
            return text.to_string();
        }
        let c = chars(text);
        let mut at = self.at.clone();
        at.resize(c.len(), 0);
        let mut out = String::new();
        for (a, b) in lines(&c) {
            let bits = self.holds(b);
            if bits & QUOTE != 0 {
                out.push_str(&">".repeat(quotes(bits)));
                out.push_str(if a < b { " " } else { "" });
            }
            let mut a = a;
            if let Some((n, numbered)) = marker(&c, &at, (a, b)) {
                out.push_str(&"   ".repeat(level(bits) + 1));
                if numbered {
                    out.extend(&c[a + 2..a + n]);
                } else {
                    out.push_str("- ");
                }
                a += n;
            }
            for i in a..b {
                if c[i] == PIC {
                    if let Some(p) = self.picture_at(i) {
                        out.push_str(&format!("[image: {}]", p.name));
                    }
                    continue;
                }
                out.push(c[i]);
                let k = self.link_no(i);
                if k != 0 && (i + 1 == b || self.link_no(i + 1) != k) {
                    let (from, to, url) = self.link_span(i).unwrap_or((i, i + 1, String::new()));
                    let text: String = c[from..to].iter().collect();
                    let bare = |s: &str| s.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("mailto:").trim_end_matches('/').to_string();
                    if !url.is_empty() && bare(&url) != bare(&text) {
                        out.push_str(&format!(" <{url}>"));
                    }
                }
            }
            out.push('\n');
        }
        out.pop();
        out
    }
}

/// Reads HTML (a saved draft's, or what was copied somewhere) into text and styles.
pub fn from_html(html: &str) -> (String, Rich) {
    let doc = crate::html::parse(html);
    let mut r = Reader::default();
    r.kids(&doc.root, 0, 0, false);
    r.rich.end = r.line;
    while r.text.last() == Some(&'\n') {
        r.text.pop();
        r.rich.end = r.rich.at.pop().unwrap_or(0) & LINE;
    }
    let text: String = r.text.iter().map(|c| if *c == '\u{a0}' { ' ' } else { *c }).collect();
    // a direction is only kept where it isn't the one the line would have anyway
    for (i, (_, b)) in lines(&r.text).into_iter().enumerate() {
        let told = r.rich.holds(b) & DIR;
        r.rich.hold(b, DIR, 0);
        if told != 0 && r.rich.directions(&text)[i] != (told == RTL) {
            r.rich.hold(b, DIR, told);
        }
    }
    (text, r.rich)
}

#[derive(Default)]
struct Reader {
    text: Vec<char>,
    rich: Rich,
    /// how the current line is set
    line: u64,
    /// the current line has something on it
    filled: bool,
    /// a block ended: the next content starts a new line
    pending: bool,
    /// ... with an empty one before it: there's room between the two
    gap: bool,
    lists: Vec<(bool, usize)>,
}

/// Whether there's room above and below an element, about a line of it: paragraphs have it, and
/// whatever says so.
fn room(e: &El) -> [bool; 2] {
    let word = e.classes().any(|c| c.starts_with("Mso"));
    let mut out = [matches!(e.tag.as_str(), "p" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") && !word || e.tag == "blockquote" && e.attr("style").is_none() && !crate::folds::around(e); 2];
    for d in crate::html::parse_decls(e.attr("style").unwrap_or("")) {
        let big = |v: &str| matches!(crate::css::parse_len(v, 13.0), Some(crate::css::Len::Px(p)) if p >= 6.0);
        let all: Vec<&str> = d.value.split_whitespace().collect();
        match (d.name.as_str(), &all[..]) {
            ("margin", [v]) | ("margin", [v, _]) => out = [big(v); 2],
            ("margin", [t, _, b]) | ("margin", [t, _, b, _]) => out = [big(t), big(b)],
            ("margin-top", [v]) => out[0] = big(v),
            ("margin-bottom", [v]) => out[1] = big(v),
            _ => {}
        }
    }
    out
}

impl Reader {
    fn put(&mut self, ch: char, at: u64, line: u64) {
        if self.pending {
            self.pending = false;
            self.text.push('\n');
            self.rich.at.push(self.line);
        }
        if std::mem::take(&mut self.gap) && !self.text.is_empty() {
            // (in as many quotes as both of the lines it's between)
            let both = if quotes(self.line) < quotes(line) || line & OLD != 0 { self.line } else { line };
            self.text.push('\n');
            self.rich.at.push(both & (QUOTE | OLD | DIR));
        }
        self.line = line;
        self.text.push(ch);
        self.rich.at.push(if ch == '\n' { at & STYLES | line } else { at });
    }

    fn edge(&mut self) {
        if self.filled {
            self.pending = true;
            self.filled = false;
        }
    }

    fn kids(&mut self, el: &El, at: u64, line: u64, pre: bool) {
        el.kids.iter().for_each(|n| self.node(n, at, line, pre));
    }

    fn node(&mut self, n: &Node, at: u64, line: u64, pre: bool) {
        match n {
            Node::Text(t) => {
                for ch in t.chars() {
                    let ws = matches!(ch, ' ' | '\t' | '\r' | '\n');
                    if ws && !pre {
                        if self.filled && self.text.last() != Some(&' ') {
                            self.put(' ', at, line);
                        }
                    } else if ch == '\n' {
                        self.put('\n', 0, line);
                        self.filled = false;
                    } else if ch != PIC && ch != '\r' {
                        // stays apart from ordinary spaces (those collapse) until the end
                        self.put(ch, at, line);
                        self.filled = true;
                    }
                }
            }
            Node::El(e) => self.el(e, at, line, pre),
        }
    }

    fn el(&mut self, e: &El, at: u64, line: u64, pre: bool) {
        let mut a = at;
        let mut l = line;
        match e.tag.as_str() {
            "br" => {
                self.put('\n', at, line);
                self.filled = false;
                return;
            }
            "style" | "script" | "head" | "title" => return,
            "hr" => {
                self.edge();
                (0..32).for_each(|_| self.put('_', at & !LINK, line));
                self.filled = true;
                self.edge();
                return;
            }
            "img" => {
                if let Some(cid) = e.attr("src").and_then(|s| s.strip_prefix("cid:")) {
                    // (its style counts more)
                    let style = crate::html::parse_decls(e.attr("style").unwrap_or(""));
                    let told = |k: &str| style.iter().find(|d| d.name == k).and_then(|d| match crate::css::parse_len(&d.value, 13.0) {
                        Some(crate::css::Len::Px(p)) => Some(p),
                        _ => None,
                    });
                    let n = |k: &str| told(k).or(e.attr(k).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())).unwrap_or(0.0) as u32;
                    let p = Picture { cid: cid.to_string(), w: n("width"), h: n("height"), name: e.attr("alt").unwrap_or("").to_string() };
                    let k = self.rich.add_link(p.link());
                    if k > 0 {
                        self.put(PIC, k << LINK_SHIFT, line);
                        self.filled = true;
                    }
                }
                return;
            }
            "b" | "strong" => a |= BOLD,
            "i" | "em" => a |= ITALIC,
            "u" | "ins" => a |= UNDERLINE,
            "s" | "strike" | "del" => a |= STRIKE,
            "h1" | "h2" | "h3" => a = a & !SIZE | 2 << SIZE_SHIFT | BOLD,
            "a" => {
                if let Some(h) = e.attr("href").filter(|h| !h.is_empty() && !h.starts_with("cid:")) {
                    // a typed address became a link when it was saved; it will again
                    let label = text_of(e);
                    if h != label && h != format!("http://{label}") && h != format!("mailto:{label}") {
                        a = a & !LINK | self.rich.add_link(h.to_string()) << LINK_SHIFT;
                    }
                }
            }
            "font" => {
                if let Some(n) = e.attr("size").and_then(|s| s.parse::<u64>().ok()) {
                    a = a & !SIZE | [0, 1, 0, 0, 2, 2, 3, 3][n.min(7) as usize] << SIZE_SHIFT;
                }
                if let Some(f) = e.attr("face") {
                    a = a & !FONT | font_no(f) << FONT_SHIFT;
                }
                if let Some(c) = e.attr("color") {
                    a = a & !COLOR | self.color(c, true) << COLOR_SHIFT;
                }
            }
            _ => {}
        }
        let list = matches!(e.tag.as_str(), "ul" | "ol");
        let block = list || matches!(e.tag.as_str(), "div" | "p" | "li" | "blockquote" | "table" | "tr" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "center" | "section");
        let mut bar = e.has_class("gmail_quote") || e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("cite"));
        for crate::html::Decl { name: k, value: v, .. } in crate::html::parse_decls(e.attr("style").unwrap_or("")) {
            match k.as_str() {
                "font-weight" => a = a & !BOLD | if v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600) { BOLD } else if v == "normal" || v == "400" { 0 } else { a & BOLD },
                "font-style" => a = a & !ITALIC | if v == "italic" { ITALIC } else if v == "normal" { 0 } else { a & ITALIC },
                "text-decoration" | "text-decoration-line" => {
                    if v.contains("underline") && e.tag != "a" {
                        a |= UNDERLINE;
                    }
                    if v.contains("line-through") {
                        a |= STRIKE;
                    }
                }
                "font-family" => a = a & !FONT | font_no(&v) << FONT_SHIFT,
                "font-size" => a = a & !SIZE | size_no(&v) << SIZE_SHIFT,
                "color" if e.tag != "a" => a = a & !COLOR | self.color(&v, true) << COLOR_SHIFT,
                "background-color" | "background" if !block => a = a & !BACK | self.color(&v, false) << BACK_SHIFT,
                "text-align" if block => l = l & !ALIGN | align_no(&v),
                "border-left" | "border-left-width" | "border-right" | "border-right-width" => bar |= !v.contains("none") && !v.starts_with('0'),
                _ => {}
            }
        }
        if block {
            if let Some(v) = e.attr("align") {
                l = l & !ALIGN | align_no(v);
            }
            match e.attr("dir") {
                Some("rtl") => l = l & !DIR | RTL,
                Some("ltr") => l = l & !DIR | LTR,
                Some(_) => l &= !DIR,
                None => {}
            }
        }
        let deeper = |l: u64| l & !INDENT | ((level(l) + 1).min(7) as u64) << INDENT_SHIFT;
        match e.tag.as_str() {
            "center" => l = l & !ALIGN | CENTER,
            "blockquote" if bar => l = l & !QUOTE | quoted(quotes(l) + 1),
            "blockquote" => l = deeper(l),
            // (the first list is at depth 0, the one in it at 1)
            "ul" | "ol" if self.lists.is_empty() => l &= !INDENT,
            "ul" | "ol" => l = deeper(l),
            _ => {}
        }
        let [over, under] = if block { room(e) } else { [false; 2] };
        if block {
            self.edge();
            self.gap |= over;
        }
        if list {
            let first = e.attr("start").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1);
            self.lists.push((e.tag == "ol", first.clamp(1, 1_000_000) - 1));
        }
        if e.tag == "li" {
            let deep = level(l);
            let m = match self.lists.last_mut() {
                Some((true, k)) => {
                    *k += 1;
                    label(true, deep, *k)
                }
                _ => label(false, deep, 0),
            };
            for ch in m.chars() {
                self.put(ch, LIST, l);
            }
        }
        let pre = pre || e.tag == "pre";
        if e.has_class("gmail_attr") || e.has_class("moz-cite-prefix") || e.tag == "blockquote" && !e.has_class("gmail_quote") && crate::folds::quote(e) {
            self.kids(e, a, l | OLD, pre);
        } else if e.tag != "blockquote" && l & OLD == 0 && crate::folds::around(e) {
            // the mail that's answered; what's in there after a quote is an answer
            let mut under = false;
            for n in &e.kids {
                let quote = matches!(n, Node::El(e) if e.tag == "blockquote" && crate::folds::quote(e) || crate::folds::inner(e));
                self.node(n, a, if under && !quote { l } else { l | OLD }, pre);
                under |= quote;
            }
        } else {
            self.kids(e, a, l, pre);
        }
        if e.tag == "li" && !self.filled && self.text.last() == Some(&' ') {
            self.filled = true; // an empty item still takes a line
        }
        if list {
            self.lists.pop();
        }
        if e.tag == "td" && self.filled {
            self.put(' ', 0, l); // (tables come out as lines)
        }
        if block {
            self.edge();
            self.gap |= under;
        }
    }

    /// The index of a CSS color. The usual black text and white behind it are none at all.
    fn color(&mut self, v: &str, text: bool) -> u64 {
        let Some(c) = crate::css::parse_color(v).filter(|c| c.a() > 0) else { return 0 };
        let (r, g, b) = (c.r() as u32, c.g() as u32, c.b() as u32);
        let grey = r.max(g).max(b) - r.min(g).min(b) < 8;
        if grey && (text && r < 0x30 || !text && r > 0xfa) {
            return 0;
        }
        self.rich.color_no(r << 16 | g << 8 | b)
    }
}

/// Whether a mail looks about the same as text in the box: what's more than words with their
/// looks can only be shown as a picture of it.
pub fn fits(html: &str) -> bool {
    fn plain(e: &El) -> bool {
        let fine = match e.tag.as_str() {
            "table" | "svg" | "video" | "audio" | "button" | "input" | "select" | "textarea" => false,
            // (one that only counts readers doesn't show)
            "img" => !e.attr("src").is_some_and(|s| s.starts_with("http") || s.starts_with("//") || s.starts_with("data:")) || ["width", "height"].iter().any(|k| e.attr(k).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).is_some_and(|n| n <= 1.0)),
            _ => e.attr("background").is_none(),
        };
        fine && !crate::html::parse_decls(e.attr("style").unwrap_or("")).iter().any(|d| match d.name.as_str() {
            "background-image" | "float" => d.value != "none",
            "background" | "background-color" => d.value.contains("url(") || d.value.contains("gradient") || crate::render::BLOCK_TAGS.contains(&e.tag.as_str()) && crate::css::parse_color(&d.value).is_some_and(|c| c.a() > 0 && (c.r() < 0xf0 || c.g() < 0xf0 || c.b() < 0xf0)),
            "display" => d.value.contains("flex") || d.value.contains("grid") || d.value.contains("table"),
            _ => false,
        }) && e.kids.iter().all(|n| !matches!(n, Node::El(e) if !plain(e)))
    }
    html.len() < 400_000 && {
        let doc = crate::html::parse(html);
        plain(&doc.root) && text_of(&doc.root).len() < LONGEST
    }
}

/// How long a mail in the text can be: with more than this typing would get slow.
pub const LONGEST: usize = 40_000;

fn font_no(face: &str) -> u64 {
    let first = face.split(',').next().unwrap_or("").trim().trim_matches(['"', '\'']).to_lowercase();
    match first.as_str() {
        "courier new" | "courier" | "consolas" => 2,
        "times" | "serif" => 1,
        _ => FONTS.iter().position(|f| f.1.split(',').next() == Some(first.as_str())).unwrap_or(0) as u64,
    }
}

fn size_no(v: &str) -> u64 {
    let px = match v {
        "xx-small" | "x-small" => 10.0,
        "large" => 18.0,
        "x-large" | "xx-large" | "xxx-large" => 32.0,
        _ => {
            let n: f32 = v.trim_end_matches(|c: char| c.is_alphabetic() || c == '%').trim().parse().unwrap_or(13.0);
            n * if v.ends_with("pt") {
                4.0 / 3.0
            } else if v.ends_with("em") {
                13.0
            } else if v.ends_with('%') {
                0.13
            } else {
                1.0
            }
        }
    };
    if px < 11.5 {
        1
    } else if px < 17.0 {
        0
    } else if px < 25.0 {
        2
    } else {
        3
    }
}

fn align_no(v: &str) -> u64 {
    match v.trim().to_ascii_lowercase().as_str() {
        "left" => LEFT,
        "center" => CENTER,
        "right" => RIGHT,
        _ => 0,
    }
}

fn text_of(e: &El) -> String {
    e.kids
        .iter()
        .map(|n| match n {
            Node::Text(t) => t.clone(),
            Node::El(e) => text_of(e),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types `s` at `pos` the way the text box would.
    fn typed(r: &mut Rich, t: &mut String, pos: usize, s: &str) -> usize {
        let mut cur = pos;
        for ch in s.chars() {
            let old = t.clone();
            let mut c = chars(t);
            c.insert(cur, ch);
            *t = c.into_iter().collect();
            cur += 1;
            if let Some(k) = r.edited(&old, t, Some(cur)) {
                cur = k;
            }
        }
        cur
    }

    fn deleted(r: &mut Rich, t: &mut String, pos: usize) -> usize {
        let old = t.clone();
        let mut c = chars(t);
        c.remove(pos - 1);
        *t = c.into_iter().collect();
        r.edited(&old, t, Some(pos - 1)).unwrap_or(pos - 1)
    }

    fn len(t: &str) -> usize {
        t.chars().count()
    }

    #[test]
    fn styles_follow_the_text() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "hello world");
        r.toggle(&t, BOLD, (6, 11));
        typed(&mut r, &mut t, 0, "oh ");
        assert_eq!(r.html(&t), "<div>oh hello <b>world</b></div>");
        // typing goes on in bold at its end, and a style can be switched off for new text
        let end = typed(&mut r, &mut t, 14, "s");
        r.toggle(&t, BOLD, (end, end));
        typed(&mut r, &mut t, end, "!");
        assert_eq!(r.html(&t), "<div>oh hello <b>worlds</b>!</div>");
        // toggling a selection that's all bold takes it off
        r.toggle(&t, BOLD, (9, 15));
        assert_eq!(r.html(&t), "<div>oh hello worlds!</div>");
        assert_eq!(r.at.len(), len(&t));
    }

    #[test]
    fn repeated_letters_use_the_cursor() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "aaaa");
        r.toggle(&t, BOLD, (2, 4));
        typed(&mut r, &mut t, 1, "a");
        assert_eq!(r.html(&t), "<div>aaa<b>aa</b></div>");
    }

    #[test]
    fn a_style_goes_on_over_lines() {
        let (mut r, mut t) = (Rich::default(), String::new());
        r.toggle(&t, BOLD, (0, 0));
        typed(&mut r, &mut t, 0, "one\n\ntwo");
        assert_eq!(r.html(&t), "<div><b>one</b></div><div><br></div><div><b>two</b></div>");
        // what replaces something looks like it
        let old = std::mem::replace(&mut t, "one\n\n2".into());
        r.edited(&old, &mut t, Some(6));
        assert!(r.html(&t).ends_with("<div><b>2</b></div>"));
        // a selection over several lines that's all bold is bold to the toolbar too
        let (t, mut r) = from_html("<div><b>one</b></div><div><b>two</b></div>");
        assert_eq!(r.active(&t, (0, 7)) & BOLD, BOLD);
        r.toggle(&t, BOLD, (0, 7));
        assert_eq!(r.html(&t), "<div>one</div><div>two</div>");
    }

    #[test]
    fn lists() {
        let (mut r, mut t) = (Rich::default(), String::new());
        let c = typed(&mut r, &mut t, 0, "milk");
        let (_, c) = r.toggle_list(&mut t, (c, c), false);
        assert_eq!(t, "  • milk");
        let c = typed(&mut r, &mut t, c, "\neggs");
        assert_eq!(r.html(&t), "<ul><li style=\"margin-left:15px\">milk</li><li style=\"margin-left:15px\">eggs</li></ul>");
        // Enter on an empty item ends the list
        let c = typed(&mut r, &mut t, c, "\n\ndone");
        assert_eq!(t, "  • milk\n  • eggs\ndone");
        assert_eq!(c, len(&t));
        // numbered, and renumbered when one goes
        let n = len(&t);
        r.toggle_list(&mut t, (0, n), true);
        assert_eq!(t, "  1. milk\n  2. eggs\n  3. done");
        assert_eq!(r.at.len(), len(&t));
        // Backspace right after the number makes it a plain line and restarts the count
        let c = deleted(&mut r, &mut t, len("  1. milk\n  2. "));
        assert_eq!(t, "  1. milk\neggs\n  1. done");
        assert_eq!(c, 10);
    }

    #[test]
    fn lists_in_lists() {
        let (mut r, mut t) = (Rich::default(), String::new());
        r.toggle_list(&mut t, (0, 0), true);
        let c = typed(&mut r, &mut t, 5, "a\nb");
        let (_, c) = r.indent(&mut t, (c, c), 1);
        assert_eq!((t.as_str(), c), ("  1. a\n  1. b", 13));
        let c = typed(&mut r, &mut t, c, "\nc\n");
        // Enter on an empty one: a step out, where the count goes on
        let c = typed(&mut r, &mut t, c, "\nd");
        assert_eq!((t.as_str(), c), ("  1. a\n  1. b\n  2. c\n  2. d", len(&t)));
        let li = "<li style=\"margin-left:15px\">";
        let html = format!("<ol>{li}a</li><ol>{li}b</li>{li}c</li></ol>{li}d</li></ol>");
        assert_eq!(r.html(&t), html);
        let (t2, r2) = from_html(&html);
        assert_eq!((t2, r2.html(&t)), (t.clone(), html));
        assert_eq!(r.plain(&t), "   1. a\n      1. b\n      2. c\n   2. d");
        // all the way out, and out of the list
        let (s, _) = r.indent(&mut t, (c, c), -1);
        assert_eq!((t.as_str(), s), ("  1. a\n  1. b\n  2. c\nd", len(&t)));
        // other bullets further in
        let (mut r, mut t) = (Rich::default(), "x".to_string());
        r.toggle_list(&mut t, (0, 0), false);
        r.indent(&mut t, (0, 0), 1);
        assert_eq!(t, "  ◦ x");
    }

    #[test]
    fn typed_dashes_and_numbers_stay_text() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "1. one\n- two");
        assert_eq!(r.html(&t), "<div>1. one</div><div>- two</div>");
    }

    #[test]
    fn links() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "see here now");
        r.set_link(&mut t, (4, 8), "this page", "https://example.com/?a=1&b=2");
        assert_eq!(r.html(&t), "<div>see <a href=\"https://example.com/?a=1&amp;b=2\">this page</a> now</div>");
        assert_eq!(r.plain(&t), "see this page <https://example.com/?a=1&b=2> now");
        assert_eq!(r.link_span(6).unwrap().0, 4);
        // text added after the link isn't part of it
        let end = len(&t) - 4;
        typed(&mut r, &mut t, end, "!");
        assert!(r.html(&t).contains("</a>! now"));
        // but inside it is
        typed(&mut r, &mut t, 5, "x");
        assert!(r.html(&t).contains(">txhis page</a>"));
    }

    #[test]
    fn drafts_come_back_the_same() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "Hi Dana,\n\nשלום עולם bold  two\nsee www.google.com ok\nitem\nlast");
        r.toggle(&t, BOLD, (20, 24));
        r.toggle(&t, ITALIC | UNDERLINE, (0, 2));
        let n = len(&t);
        r.toggle_list(&mut t, (n - 9, n), true);
        r.set_link(&mut t, (3, 7), "Dana", "https://dana.example");
        let html = r.html(&t);
        let (t2, r2) = from_html(&html);
        assert_eq!(t2, t);
        assert_eq!(r2.html(&t2), html);
        // a draft written in Gmail itself
        let (t, r) = from_html("<div dir=\"ltr\">one<div><br></div><div><b>two</b>&nbsp; x</div><ul><li>a</li><li>b</li></ul></div>");
        assert_eq!(t, "one\n\ntwo  x\n  • a\n  • b");
        assert_eq!(r.at[5] & BOLD, BOLD);
    }

    #[test]
    fn fonts_sizes_and_colors() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "red big mono back");
        r.set(&t, (0, 3), COLOR, 9 << COLOR_SHIFT);
        r.set(&t, (4, 7), SIZE, 3 << SIZE_SHIFT);
        r.set(&t, (8, 12), FONT, 2 << FONT_SHIFT);
        r.set(&t, (13, 17), BACK, 11 << BACK_SHIFT);
        r.set(&t, (13, 17), SIZE | COLOR, 1 << SIZE_SHIFT | 16 << COLOR_SHIFT);
        let html = r.html(&t);
        assert_eq!(html, "<div><font color=\"#ff0000\">red</font> <font size=\"6\">big</font> <font face=\"monospace\">mono</font> <font size=\"1\" color=\"#ff00ff\"><span style=\"background-color:#ffff00\">back</span></font></div>");
        let (t2, r2) = from_html(&html);
        assert_eq!((t2.as_str(), r2.html(&t2)), (t.as_str(), html));
        // as other programs write them, and a color of their own
        let (t, r) = from_html("<p style=\"text-align:center\"><span style=\"font-family:'Courier New';font-size:14pt;color:#123456;background-color:transparent\">x</span><span style=\"color:rgb(34,34,34);font-size:13px\">y</span></p>");
        assert_eq!(r.html(&t), "<div style=\"text-align:center\"><font size=\"4\" color=\"#123456\" face=\"monospace\">x</font>y</div>");
        // put into another text, that color comes along
        let (mut a, mut ra) = from_html("<font color=\"#654321\">a</font>b");
        ra.insert(&mut a, (1, 1), &t, &r);
        assert!(ra.html(&a).contains("color=\"#123456\"") && ra.html(&a).contains("color=\"#654321\""), "{}", ra.html(&a));
    }

    #[test]
    fn whole_lines() {
        let (mut r, mut t) = (Rich::default(), String::new());
        r.set_lines(&t, (0, 0), ALIGN, CENTER);
        let c = typed(&mut r, &mut t, 0, "title\nstill");
        assert_eq!(r.html(&t), "<div style=\"text-align:center\">title</div><div style=\"text-align:center\">still</div>");
        r.set_lines(&t, (c, c), ALIGN, 0);
        r.set_lines(&t, (c, c), DIR, RTL);
        assert_eq!(r.html(&t), "<div style=\"text-align:center\">title</div><div dir=\"rtl\">still</div>");
        let (t2, r2) = from_html(&r.html(&t));
        assert_eq!((t2.as_str(), r2.html(&t2)), (t.as_str(), r.html(&t)));
        // joined with Backspace: as the first of them
        deleted(&mut r, &mut t, 6);
        assert_eq!(r.html(&t), "<div style=\"text-align:center\">titlestill</div>");
        // ... but an empty line before it leaves nothing behind
        let (mut t, mut r) = from_html("<div style=\"text-align:right\"><br></div><div style=\"text-align:center\">x</div>");
        deleted(&mut r, &mut t, 1);
        assert_eq!(r.html(&t), "<div style=\"text-align:center\">x</div>");
        // Hebrew needs no telling, and what comes after it goes on that way
        let (t, r) = from_html("<div dir=\"rtl\">שלום</div><div dir=\"rtl\">12:30</div>");
        assert!(r.is_plain());
        assert_eq!(r.html(&t), "<div dir=\"rtl\">שלום</div><div dir=\"rtl\">12:30</div>");
        let (t, r) = from_html("<div dir=\"rtl\">שלום</div><div dir=\"ltr\">12:30</div>");
        assert_eq!(r.html(&t), "<div dir=\"rtl\">שלום</div><div dir=\"ltr\">12:30</div>");
    }

    #[test]
    fn quotes_and_indents() {
        let (mut r, mut t) = (Rich::default(), "a\nb\nc".to_string());
        r.set_lines(&t, (2, 2), QUOTE, QUOTED);
        r.indent(&mut t, (4, 4), 1);
        r.indent(&mut t, (4, 4), 1);
        let html = r.html(&t);
        assert_eq!(html, "<div>a</div><blockquote class=\"gmail_quote\" style=\"margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex\"><div>b</div></blockquote><blockquote style=\"margin:0px 0px 0px 40px;border:none;padding:0px\"><blockquote style=\"margin:0px 0px 0px 40px;border:none;padding:0px\"><div>c</div></blockquote></blockquote>");
        let (t2, r2) = from_html(&html);
        assert_eq!((t2.as_str(), r2.html(&t2)), (t.as_str(), html));
        assert_eq!(r.plain(&t), "a\n> b\nc");
    }

    /// What Gmail puts under an answer.
    const ASKED: &str = "<div class=\"gmail_quote gmail_quote_container\"><div dir=\"ltr\" class=\"gmail_attr\">On Mon, Dec 21, 2026 at 9:00 AM Ron &lt;<a href=\"mailto:r@x.com\">r@x.com</a>&gt; wrote:<br></div><blockquote class=\"gmail_quote\" style=\"margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex\"><div dir=\"ltr\">First?<div>Second?</div><div><br></div><div class=\"gmail_quote\"><div class=\"gmail_attr\">On Sun Dana wrote:</div><blockquote class=\"gmail_quote\" style=\"border-left:1px solid\">older</blockquote></div></div></blockquote></div>";

    /// The lines with the number of quotes they're in; an own one has a dot before it.
    fn told(r: &Rich, t: &str) -> String {
        let c = chars(t);
        let line = |&(a, b): &(usize, usize)| {
            let bits = r.holds(b);
            format!("{}{} {}", if bits & OLD == 0 { "." } else { "" }, quotes(bits), c[a..b].iter().collect::<String>())
        };
        lines(&c).iter().map(line).collect::<Vec<_>>().join("\n")
    }

    /// An answer above that mail, all of it in one text.
    fn answer(own: &str) -> (Rich, String) {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, own);
        let (q, mut old) = from_html(ASKED);
        old.make_old(&q);
        r.append(&mut t, &q, &old, true);
        (r, t)
    }

    const OLDER: &str = "0 On Mon, Dec 21, 2026 at 9:00 AM Ron <r@x.com> wrote:\n1 First?\n1 Second?\n1 \n1 On Sun Dana wrote:\n2 older";

    #[test]
    fn a_quoted_mail_in_the_text() {
        let (r, t) = answer("Hi");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{OLDER}"));
        assert_eq!(r.old_from(&t), Some(4));
        assert_eq!(r.own_lines(&t, 4), []);
        // whose the lines are is read from the mail, too
        let (q, read) = from_html(ASKED);
        assert_eq!(told(&read, &q), OLDER);
        // for programs that show no looks: a ">" for each quote
        assert_eq!(r.plain(&t), "Hi\n\nOn Mon, Dec 21, 2026 at 9:00 AM Ron <r@x.com> wrote:\n> First?\n> Second?\n>\n> On Sun Dana wrote:\n>> older");
        // as a mail again: in Gmail's boxes, and read back it's the same
        let (part, own) = r.part(&t, 4, len(&t));
        let html = own.html(&part);
        assert!(html.starts_with("<div class=\"gmail_quote gmail_quote_container\"><div dir=\"ltr\" class=\"gmail_attr\"><div>On Mon"), "{html}");
        assert_eq!((html.matches("<blockquote").count(), html.matches("</blockquote>").count(), html.matches("gmail_quote_container").count()), (2, 2, 1), "{html}");
        let (again, back) = from_html(&html);
        assert_eq!((again.as_str(), told(&back, &again)), (part.as_str(), told(&own, &part)));
        assert_eq!(back.print(&again, 0, len(&again)), own.print(&part, 0, len(&part)));
        // up to seven and more in each other
        let deep = "<blockquote type=\"cite\">".repeat(20) + "x";
        let (x, r) = from_html(&deep);
        assert_eq!((x.as_str(), quotes(r.end)), ("x", 15));
    }

    #[test]
    fn enter_leaves_a_quote() {
        let at = |t: &str, s: &str| t.find(s).map(|b| t[..b].chars().count()).unwrap();
        // at the end of a quoted line: under it, before the next one
        let (mut r, mut t) = answer("Hi");
        let end = at(&t, "First?") + 6;
        let c = typed(&mut r, &mut t, end, "\nYes");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{}", OLDER.replace("First?", "First?\n.0 Yes")));
        assert_eq!(c, at(&t, "Yes") + 3);
        assert_eq!(r.own_lines(&t, 4), [(c - 3, c)]);
        // ... where Enter goes on as everywhere
        let c = typed(&mut r, &mut t, c, "\nSure");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{}", OLDER.replace("First?", "First?\n.0 Yes\n.0 Sure")));
        assert_eq!(c, at(&t, "Sure") + 4);
        let from = r.old_from(&t).unwrap();
        let (part, own) = r.part(&t, from, len(&t));
        let html = own.html(&part);
        // the answer is in none of the boxes: nobody's program may hide it
        assert!(html.contains("</blockquote></div><div>Yes</div><div>Sure</div><div class=\"gmail_quote gmail_quote_container\"><blockquote"), "{html}");
        assert_eq!(html.matches("gmail_attr").count(), 1);
        let (again, back) = from_html(&html);
        assert_eq!((again.as_str(), told(&back, &again)), (part.as_str(), told(&own, &part)));
        // in the middle of one: between its halves
        let (mut r, mut t) = answer("Hi");
        let mid = at(&t, "cond?");
        let c = typed(&mut r, &mut t, mid, "\n");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{}", OLDER.replace("Second?", "Se\n.0 \n1 cond?")));
        assert_eq!(c, mid + 1);
        // at its start: above it, and that's where the cursor is
        let (mut r, mut t) = answer("Hi");
        let start = at(&t, "Second?");
        let c = typed(&mut r, &mut t, start, "\nNo");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{}", OLDER.replace("1 Second?", ".0 No\n1 Second?")));
        assert_eq!(c, start + 2);
        // on an empty one: that one
        let (mut r, mut t) = answer("Hi");
        let empty = at(&t, "Second?") + 8;
        let c = typed(&mut r, &mut t, empty, "\nOK");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{}", OLDER.replace("\n1 \n", "\n.0 OK\n")));
        assert_eq!(c, empty + 2);
        // at the very end
        let (mut r, mut t) = answer("Hi");
        let end = len(&t);
        typed(&mut r, &mut t, end, "\nBye");
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{OLDER}\n.0 Bye"));
        // Shift+Enter stays in it
        let (mut r, mut t) = answer("Hi");
        let old = t.clone();
        let k = at(&t, "First?") + 6;
        t.insert(t.char_indices().nth(k).unwrap().0, '\n');
        assert_eq!(r.changed(&old, &mut t, Some(k + 1), true), None);
        assert_eq!(told(&r, &t), format!(".0 Hi\n.0 \n{}", OLDER.replace("First?", "First?\n1 ")));
        // a quote that was made here is left the same way, and its looks stay behind
        let (mut r, mut t) = (Rich::default(), "said".to_string());
        r.at = vec![BOLD; 4];
        r.set_lines(&t, (0, 0), QUOTE, QUOTED);
        typed(&mut r, &mut t, 4, "\nme");
        assert_eq!(told(&r, &t), ".1 said\n.0 me");
        assert!(r.html(&t).ends_with("<div><b>said</b></div></blockquote><div>me</div>"), "{}", r.html(&t));
    }

    #[test]
    fn whose_a_line_is() {
        let at = |t: &str, s: &str| t.find(s).map(|b| t[..b].chars().count()).unwrap();
        let forward = "<div class=\"gmail_quote gmail_quote_container\"><div dir=\"ltr\" class=\"gmail_attr\">---------- Forwarded message ---------<br>From: Ron<br></div><br><br><div dir=\"ltr\">One<div><br></div><div>Two words</div></div></div>";
        let read = || {
            let (t, mut r) = from_html(forward);
            r.make_old(&t);
            (r, t)
        };
        let (r, t) = read();
        assert_eq!(told(&r, &t), "0 ---------- Forwarded message ---------\n0 From: Ron\n0 \n0 \n0 One\n0 \n0 Two words");
        // a new line in there is written here, a changed one isn't
        let (mut r, mut t) = read();
        let c = at(&t, "One") + 3;
        typed(&mut r, &mut t, c, "\nLook!");
        typed(&mut r, &mut t, 0, "\n");
        let end = len(&t);
        typed(&mut r, &mut t, end, "!");
        let c = at(&t, "words");
        typed(&mut r, &mut t, c, "\n");
        assert_eq!(told(&r, &t), ".0 \n0 ---------- Forwarded message ---------\n0 From: Ron\n0 \n0 \n0 One\n.0 Look!\n0 \n0 Two \n0 words!");
        // and so is what's typed on an empty line, or put in place of all of a line
        let (mut r, mut t) = read();
        let c = at(&t, "One") - 1;
        typed(&mut r, &mut t, c, "FYI");
        let old = t.clone();
        t = t.replace("Two words", "3");
        let c = len(&t);
        r.edited(&old, &mut t, Some(c));
        assert_eq!(told(&r, &t), "0 ---------- Forwarded message ---------\n0 From: Ron\n0 \n.0 FYI\n0 One\n0 \n.0 3");
        // several lines at once: the first and the last go on in what's there
        let (mut r, mut t) = read();
        let old = t.clone();
        t = t.replace("Two words", "Two a\nb\nc words");
        let c = at(&t, " words");
        r.edited(&old, &mut t, Some(c));
        assert_eq!(told(&r, &t), "0 ---------- Forwarded message ---------\n0 From: Ron\n0 \n0 \n0 One\n0 \n0 Two a\n.0 b\n0 c words");
        // all of it deleted: nothing of it is left
        let (mut r, mut t) = answer("Hi");
        let old = t.clone();
        t = "Hi\n\n".into();
        r.edited(&old, &mut t, Some(4));
        assert_eq!((told(&r, &t).as_str(), r.old_from(&t)), (".0 Hi\n.0 \n.0 ", None));
        let (mut r, mut t) = read();
        let old = std::mem::take(&mut t);
        r.edited(&old, &mut t, Some(0));
        assert_eq!((r.end, r.old_from(&t)), (0, None));
        // the first line of it joined to one's own: that's own, the rest isn't
        let (mut r, mut t) = answer("Hi");
        deleted(&mut r, &mut t, 4);
        deleted(&mut r, &mut t, 3);
        assert!(told(&r, &t).starts_with(".0 HiOn Mon") && told(&r, &t).contains("\n1 First?"), "{}", told(&r, &t));
    }

    #[test]
    fn out_of_a_quote_step_by_step() {
        let (mut r, mut t) = answer("Hi");
        let c = len(&t);
        r.indent(&mut t, (c, c), -1);
        assert!(told(&r, &t).ends_with("\n1 On Sun Dana wrote:\n1 older"), "{}", told(&r, &t));
        r.indent(&mut t, (c, c), -1);
        assert!(told(&r, &t).ends_with("\n1 On Sun Dana wrote:\n.0 older"), "{}", told(&r, &t));
        // an indentation goes first
        r.set_lines(&t, (c, c), QUOTE, QUOTED);
        r.indent(&mut t, (c, c), 1);
        r.indent(&mut t, (c, c), -1);
        assert_eq!(told(&r, &t).lines().last(), Some(".1 older"));
    }

    #[test]
    fn lists_in_a_quote() {
        let quoted = |s: &str| format!("<blockquote type=\"cite\">{s}</blockquote>");
        let (t, r) = from_html(&quoted("<ol><li>a</li><li>b</li><li>c</li></ol>"));
        assert_eq!(told(&r, &t), "1   1. a\n1   2. b\n1   3. c");
        // an answer to the second: the third stays the third, here and in the mail
        let (mut r, mut t) = (r, t);
        typed(&mut r, &mut t, 13, "\nyes");
        assert_eq!(told(&r, &t), "1   1. a\n1   2. b\n.0 yes\n1   3. c");
        let html = r.html(&t);
        assert!(html.contains("<ol start=\"3\"><li"), "{html}");
        let (t2, r2) = from_html(&html);
        assert_eq!((t2.as_str(), told(&r2, &t2)), (t.as_str(), told(&r, &t)));
        assert!(r.plain(&t).ends_with("yes\n>    3. c"), "{}", r.plain(&t));
        // in the middle of an item: both halves are ones
        let (t, r) = from_html(&quoted("<ul><li>one two</li></ul>"));
        let (mut r, mut t) = (r, t);
        typed(&mut r, &mut t, 8, "\nno");
        assert_eq!(told(&r, &t), "1   • one \n.0 no\n1   • two");
        // made a list by hand it counts from one
        let (mut r, mut t) = answer("Hi");
        let (a, b) = (t.find("First").unwrap(), t.find("Second?").unwrap() + 7);
        r.toggle_list(&mut t, (a, b), true);
        assert!(told(&r, &t).contains("1   1. First?\n1   2. Second?"), "{}", told(&r, &t));
        // a list in one's own quote goes on
        let (mut r, mut t) = (Rich::default(), String::new());
        r.set_lines(&t, (0, 0), QUOTE, QUOTED);
        r.toggle_list(&mut t, (0, 0), false);
        let c = len(&t);
        typed(&mut r, &mut t, c, "x\ny");
        assert_eq!(told(&r, &t), ".1   • x\n.1   • y");
    }

    #[test]
    fn put_into_a_quote() {
        let (mut r, mut t) = answer("Hi");
        let at = t.find("First?").unwrap() + 6;
        // lines of one's own, with a quote in them
        let (add, mut looks) = from_html(&(ASKED.to_string() + "<div>x</div><div>y</div>"));
        looks.make_own();
        let (add, looks) = looks.part(&add, 60, len(&add));
        assert_eq!(told(&looks, &add).lines().next_back(), Some(".0 y"));
        r.insert(&mut t, (at, at), &add, &looks);
        assert!(told(&r, &t).contains("\n1 x\n1 y\n1 Second?"), "{}", told(&r, &t));
        // on an empty line of the forwarded text it's written here
        let (mut t, mut r) = ("a\n\nb".to_string(), Rich::default());
        r.make_old(&t);
        r.insert(&mut t, (2, 2), "new", &Rich::default());
        assert_eq!(told(&r, &t), "0 a\n.0 new\n0 b");
    }

    #[test]
    fn plain_text_keeps_whose_it_is() {
        let (mut r, mut t) = answer("Hi");
        let was = r.plain(&t);
        r.flatten(&mut t);
        assert_eq!(t, was);
        assert_eq!((r.old_from(&t), r.at.len()), (Some(4), len(&t)));
        assert!(told(&r, &t).ends_with("\n0 > On Sun Dana wrote:\n0 >> older"), "{}", told(&r, &t));
    }

    #[test]
    fn the_same_text_has_the_same_print() {
        let (r, t) = answer("Hi");
        let part = r.print(&t, 4, len(&t));
        // other numbers for its links and colors, the same mail
        let (mut t2, mut r2) = from_html("<a href=\"https://a.example\">see</a> <font color=\"#123456\">this</font>");
        let own = r2.print(&t2, 0, len(&t2));
        let n = len(&t2);
        let (q, mut old) = from_html(ASKED);
        old.make_old(&q);
        r2.append(&mut t2, &q, &old, true);
        assert_eq!(r2.print(&t2, n + 2, len(&t2)), part);
        assert_eq!(r2.print(&t2, 0, n), own);
        // (a link that goes somewhere else, a line that's set differently)
        let mut r3 = r2.clone();
        r3.links[0] = "https://b.example".into();
        assert_ne!(r3.print(&t2, 0, n), own);
        r2.set_lines(&t2, (n + 3, n + 3), ALIGN, RIGHT);
        assert_ne!(r2.print(&t2, n + 2, len(&t2)), part);
        // taken out again, nothing is left of it
        r2.cut(&mut t2, n);
        assert_eq!((t2.as_str(), r2.print(&t2, 0, n), r2.old_from(&t2)), ("see this", own, None));
    }

    #[test]
    fn room_between_paragraphs() {
        let read = |h: &str| from_html(h).0;
        assert_eq!(read("<p>a</p><p>b</p><div>c</div><div>d</div>"), "a\n\nb\n\nc\nd");
        assert_eq!(read("<p style=\"margin:0\">a</p><p style=\"margin:0 0 10px\">b</p><p style=\"margin:0\">c</p>"), "a\nb\n\nc");
        assert_eq!(read("<p class=\"MsoNormal\">a</p><p class=\"MsoNormal\">b</p>"), "a\nb");
        assert_eq!(read("<h2>T</h2>a<hr>b"), format!("T\n\na\n{}\nb", "_".repeat(32)));
        // between two quotes it's in as many as both of them
        let (t, r) = from_html("<blockquote type=\"cite\"><p>a</p><blockquote type=\"cite\"><p>b</p></blockquote></blockquote><p>c</p>");
        assert_eq!(told(&r, &t), "1 a\n1 \n2 b\n.0 \n.0 c");
    }

    #[test]
    fn what_fits_in_the_text() {
        assert!(fits(ASKED) && fits("<p style=\"color:red;background:#fff\">x</p><img src=\"cid:1\"><img src=\"https://x.com/o.gif\" width=\"1\" height=\"1\">"));
        for no in ["<table><tr><td>x</td></tr></table>", "<img src=\"https://x.com/a.png\" width=\"300\">", "<div style=\"background-color:#1a73e8\">x</div>", "<div style=\"display:flex\">x</div>", "<div style=\"background:url(x.png)\">x</div>"] {
            assert!(!fits(no), "{no}");
        }
        assert!(!fits(&"word ".repeat(9000)));
    }

    #[test]
    fn pictures() {
        let (mut r, mut t) = (Rich::default(), "see  here".to_string());
        let p = Picture { cid: "ii_1".into(), w: 320, h: 200, name: "cat | \"dog\".png".into() };
        assert_eq!(r.set_picture(&mut t, (4, 4), &p), 5);
        let html = r.html(&t);
        assert_eq!(html, "<div>see <img src=\"cid:ii_1\" alt=\"cat | &quot;dog&quot;.png\" width=\"320\" height=\"200\"> here</div>");
        assert_eq!(r.plain(&t), "see [image: cat | \"dog\".png] here");
        let (t2, r2) = from_html(&html);
        assert_eq!(r2.pictures(&t2), [(4, p.clone())]);
        // what's typed next to it isn't a picture, and one without its link goes away
        let c = typed(&mut r, &mut t, 5, "x");
        assert_eq!((r.pictures(&t).len(), r.link_at(4), c), (1, None, 6));
        let c = typed(&mut r, &mut t, 0, "\u{fffc}");
        assert_eq!((r.pictures(&t).len(), c, r.at.len()), (1, 0, len(&t)));
        // copied together with the text around it
        let (piece, rich) = r.slice(&t, (2, 6));
        assert_eq!((piece.as_str(), rich.pictures(&piece).len(), rich.links.len()), ("e \u{fffc}x", 1, 1));
        let end = len(&t);
        r.insert(&mut t, (end, end), &piece, &rich);
        assert_eq!((r.pictures(&t).len(), r.links.len()), (2, 1));
    }

    #[test]
    fn insert_keeps_styles_and_links() {
        // the text: "ab" with a link on b; the template: bold "X" then a link on "Y"
        let mut t = "ab".to_string();
        let mut r = Rich { at: vec![0, 1 << LINK_SHIFT], links: vec!["https://a.example".into()], ..Default::default() };
        let other = Rich { at: vec![BOLD, 1 << LINK_SHIFT], links: vec!["https://t.example".into()], ..Default::default() };
        let end = r.insert(&mut t, (1, 1), "XY", &other);
        assert_eq!(t, "aXYb");
        assert_eq!(end, 3);
        assert_eq!(r.at[1], BOLD);
        // the template's link is renumbered after the text's own
        assert_eq!(r.at[2] >> LINK_SHIFT, 2);
        assert_eq!(r.links[1], "https://t.example");
        assert_eq!(r.at[3] >> LINK_SHIFT, 1);
        // over a selection
        let (mut t, mut r) = from_html("<b>one</b><div style=\"text-align:center\">two</div>");
        assert_eq!(r.insert(&mut t, (1, 5), "-", &Rich::default()), 2);
        assert_eq!(r.html(&t), "<div><b>o</b>-wo</div>");
        // lines of a list into the middle of a line
        let (piece, rich) = from_html("<ul><li>x</li><li>y</li></ul>");
        let (mut t, mut r) = (String::new(), Rich::default());
        r.insert(&mut t, (0, 0), &piece, &rich);
        assert_eq!(t, "  • x\n  • y");
        let end = len(&t);
        assert_eq!(r.insert(&mut t, (end, end), &piece, &rich), len("  • x\n  • yx\n  • y"));
    }

    #[test]
    fn a_table_becomes_lines() {
        let (t, _) = from_html("<table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>");
        assert_eq!(t.lines().map(str::trim).collect::<Vec<_>>(), ["a b", "c d"]);
    }
}
