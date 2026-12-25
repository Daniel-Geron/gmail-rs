//! Paragraphs: letters, pictures and boxes one after the other, cut into lines the way browsers
//! do it. Where every letter stands is worked out here, also in Hebrew, so that text can be
//! selected and links are where they're seen.

use crate::breaks::{Wrap, chances};
use crate::css::Len;
use crate::frames::{Round, rhythm};
use crate::layout::{Ground, Item};
use crate::place::{At, Bases, Lay, merge, style_of};
use crate::render::{Block, BoxStyle, Dash, Edge, Flow, Fmt, Inline, VAlign};
use crate::select::{Span, TextLine};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Color32, FontId, Rect, TextFormat, Vec2, pos2, vec2};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use unicode_bidi::{BidiInfo, Level};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
use unicode_segmentation::UnicodeSegmentation;

/// A picture or a box among the letters.
const THING: char = '\u{fffc}';
/// Stands where there's nothing, so that an empty frame has a place in the line.
const EMPTY: char = '\u{2060}';
const HYPHEN: char = '\u{ad}';
/// Longer words are addresses. Those are broken when there's little room.
const LONG: usize = 24;

/// Signs that take no room and aren't drawn (fonts have boxes and hyphens for some of them).
pub fn unseen(c: char) -> bool {
    matches!(c, HYPHEN | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | THING)
}

/// Room between words, which can be more than the font has for it.
fn blank(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}')
}

/// How letters of one kind are drawn, and how high a line is for them.
pub(crate) struct Look {
    pub font: FontId,
    /// the font has no italic letters: these are slanted
    slant: bool,
    /// how far the font reaches above and below the line its letters stand on …
    pub up: f32,
    pub down: f32,
    /// … and with the room between lines
    pub above: f32,
    pub below: f32,
    /// half as high as an "x"
    half: f32,
    /// where egui puts these letters
    asc: f32,
    tall: f32,
}

/// What a [`Look`] is known by: font, weight, italic (with letters for it), little capitals, size,
/// line height.
pub(crate) type LookKey = (Option<u8>, u16, bool, bool, bool, u32, Option<u32>);

#[derive(Clone, Copy)]
struct Letter {
    /// where it is in the text
    at: usize,
    w: f32,
    /// the room frames take before and after it
    lead: f32,
    trail: f32,
    item: usize,
    /// a line may begin with it
    may: bool,
    /// ... or with it when a word is too long for a line
    cut: bool,
}

/// Words with a frame around them, or room at their sides.
struct Frame {
    /// the `Open` it's from
    item: usize,
    around: Option<usize>,
    letters: Range<usize>,
    look: Rc<Look>,
    /// how far it's above the line's letters
    raise: f32,
}

/// A paragraph, measured and ready to be cut into lines.
#[derive(Default)]
pub(crate) struct Para {
    text: String,
    letters: Vec<Letter>,
    /// the lines the mail breaks itself (which letters)
    hard: Vec<Range<usize>>,
    frames: Vec<Frame>,
    // by item: the frame it's in, its looks
    within: Vec<Option<usize>>,
    looks: Vec<Option<Rc<Look>>>,
    fmts: Vec<Arc<Fmt>>,
    /// the letters that are pictures or boxes
    things: Vec<usize>,
    /// where a word may be cut with a hyphen, and how wide that is
    hyphens: Vec<(usize, f32)>,
    /// there's something to select
    words: bool,
}

/// What fits in a line.
struct Fit {
    /// where the next one begins
    to: usize,
    /// where this one ends, without the spaces there
    end: usize,
    used: f32,
    hyphen: f32,
}

impl Para {
    fn push(&mut self, c: char, w: f32, item: usize, lead: &mut f32) {
        self.letters.push(Letter { at: self.text.len(), w, lead: std::mem::take(lead), trail: 0.0, item, may: false, cut: false });
        self.text.push(c);
    }

    /// Where a letter is in the text.
    fn at(&self, k: usize) -> usize {
        self.letters.get(k).map_or(self.text.len(), |l| l.at)
    }

    fn letter_at(&self, byte: usize) -> usize {
        self.letters.partition_point(|l| l.at < byte)
    }

    fn space(&self, k: usize) -> bool {
        self.text.as_bytes()[self.letters[k].at] == b' '
    }

    fn letter(&self, k: usize) -> char {
        self.text[self.letters[k].at..].chars().next().unwrap_or(' ')
    }

    /// These letters without the spaces, word by word.
    fn words_of(&self, r: Range<usize>) -> Vec<Range<usize>> {
        let mut out = vec![];
        let mut k = r.start;
        while k < r.end {
            let from = k;
            while k < r.end && !blank(self.letter(k)) {
                k += 1;
            }
            if k > from {
                out.push(from..k);
            }
            k += 1;
        }
        out
    }

    fn hyphen(&self, k: usize) -> f32 {
        if self.hyphens.is_empty() {
            return 0.0;
        }
        self.hyphens.binary_search_by_key(&k, |h| h.0).map_or(0.0, |i| self.hyphens[i].1)
    }

    /// The letters from `r.start` on that fit in `room`. `wait`: there's more room further down, so
    /// None when not even the first word fits.
    fn fill(&self, wide: &[f32], r: Range<usize>, room: f32, wait: bool) -> Option<Fit> {
        let room = room + HAIR;
        let (mut x, mut last) = (0.0, None);
        for k in r.clone() {
            let l = &self.letters[k];
            if k > r.start && l.may {
                // (a word is only cut with a hyphen where there's room for that)
                let hyphen = self.hyphen(k - 1);
                if hyphen == 0.0 || last.is_none() || x + hyphen <= room {
                    last = Some(k);
                }
            }
            let own = l.lead + l.trail;
            // a space at the end doesn't count
            if !self.space(k) && x + own + wide[k] > room {
                match last {
                    Some(b) => return Some(self.ended(wide, r.start, b, true)),
                    None if wait => return None,
                    // a word that's wider than the line goes on in the next one
                    None if k > r.start && l.cut => return Some(self.ended(wide, r.start, k, true)),
                    None => {}
                }
            }
            x += own + wide[k];
        }
        Some(self.ended(wide, r.start, r.end, false))
    }

    fn ended(&self, wide: &[f32], from: usize, to: usize, soft: bool) -> Fit {
        let mut end = to;
        while end > from && self.space(end - 1) {
            end -= 1;
        }
        let frames: f32 = self.letters[from..to].iter().map(|l| l.lead + l.trail).sum();
        let hyphen = if soft && end == to { self.hyphen(end - 1) } else { 0.0 };
        Fit { to, end, used: frames + wide[from..end].iter().sum::<f32>() + hyphen, hyphen }
    }

    /// The frames an item is in, the outermost first.
    fn chain(&self, item: usize) -> Vec<usize> {
        let mut out = vec![];
        let mut at = self.within[item];
        while let Some(k) = at {
            out.insert(0, k);
            at = self.frames[k].around;
        }
        out
    }
}

/// What a line can be too long and still fits, so that rounding never breaks one.
const HAIR: f32 = 0.02;

/// The next 64th of a pixel.
fn whole(w: f32) -> f32 {
    (w * 64.0).ceil() / 64.0
}

/// A picture or a box, laid out by itself at (0, 0).
struct Thing {
    size: Vec2,
    /// how far down the line is that it stands on
    base: f32,
    items: Vec<Item>,
}

/// What stays the same in all lines of a paragraph.
struct Set<'a> {
    f: &'a Flow,
    p: &'a Para,
    /// how wide every letter is, now also the pictures and boxes
    wide: Vec<f32>,
    things: Vec<Option<Thing>>,
    /// what's behind the words of every frame
    grounds: Vec<Ground>,
    links: Vec<Option<usize>>,
    on: Ground,
    para: usize,
    strut: Rc<Look>,
    /// the least a line reaches above and below the letters' line
    least: (f32, f32),
}

/// The letters of one item in a line that go the same way.
struct Piece {
    letters: Range<usize>,
    item: usize,
    rtl: bool,
    x: f32,
    w: f32,
}

/// A frame in a line: its first and last piece from the left, and its edges.
struct Reach {
    frame: usize,
    first: usize,
    last: usize,
    x: (f32, f32),
}

/// A line that's about to be placed.
struct Row<'a> {
    from: usize,
    fit: Fit,
    /// nothing goes on in the next line
    last: bool,
    rtl: bool,
    /// the order of its letters, and where the text that's for begins
    order: Option<&'a BidiInfo<'a>>,
    start: usize,
    align: Align,
    x: f32,
    room: f32,
    y: f32,
    /// how far it reaches above and below the letters' line
    reach: (f32, f32),
}

fn valign_of(i: &Inline) -> VAlign {
    match i {
        Inline::Image(im) => im.valign,
        Inline::Object(b) => style_of(b).map_or(VAlign::Baseline, |s| s.valign),
        _ => VAlign::Baseline,
    }
}

/// The room a frame takes at one of its sides.
fn edge(st: &BoxStyle, i: usize) -> f32 {
    st.margin[i].px() + st.border[i].w + st.pad[i].px()
}

impl Lay<'_, '_> {
    pub(crate) fn look(&mut self, f: &Fmt, text: &str) -> Rc<Look> {
        let key: LookKey = (f.family, f.weight, f.italic, f.italic && crate::fonts::latin(text), f.small, f.size.to_bits(), f.lh.map(f32::to_bits));
        if let Some(l) = self.looks.get(&key) {
            return l.clone();
        }
        let (family, slant) = match f.family {
            Some(i) => crate::fonts::face(i, f.weight, f.italic, text),
            None => (crate::theme::family(f.weight, f.size), f.italic),
        };
        let m = crate::fonts::metrics(&family);
        let (up, down) = m.reach(f.size);
        let lh = f.lh.unwrap_or_else(|| m.normal(f.size));
        let above = up + ((lh - up - down) / 2.0).floor();
        let size = if f.small { f.size * crate::fonts::small(&family) } else { f.size };
        let font = FontId::new(size.max(1.0), family);
        let g = self.p.layout_no_wrap("x".into(), font.clone(), Color32::WHITE);
        let (asc, tall) = g.rows.first().and_then(|r| r.row.glyphs.first()).map_or((font.size, font.size * 1.2), |g| (g.font_ascent, g.font_height));
        let l = Rc::new(Look { font, slant, up, down, above, below: lh - above, half: m.x * f.size / 2.0, asc, tall });
        self.looks.insert(key, l.clone());
        l
    }

    /// Letters as egui is to draw them: in a line whose letters stand `base` below its top.
    pub(crate) fn dressed(&self, f: &Fmt, l: &Look, base: f32, color: Color32) -> TextFormat {
        let mut tf = TextFormat::simple(l.font.clone(), color);
        tf.italics = l.slant;
        tf.extra_letter_spacing = f.spacing;
        tf.valign = Align::TOP;
        tf.line_height = Some(2.0 * (base - f.raise - l.asc) + l.tall);
        tf
    }

    /// How far below the top of a line egui's letters have to stand for looks like these.
    pub(crate) fn base_of(f: &Fmt, l: &Look) -> f32 {
        (l.asc + f.raise).max(l.asc).ceil()
    }

    /// How wide a text is that has no spaces in it.
    fn word(&mut self, s: &str, l: &Rc<Look>) -> f32 {
        let key = (Rc::as_ptr(l) as usize, s.to_string());
        if let Some(w) = self.words.get(&key) {
            return *w;
        }
        let g = self.p.layout_no_wrap(s.to_string(), l.font.clone(), Color32::WHITE);
        let w = g.rows.iter().flat_map(|r| &r.row.glyphs).map(|g| g.advance_width).sum();
        self.words.insert(key, w);
        w
    }

    fn one(&self, c: char, l: &Look) -> f32 {
        self.p.fonts_mut(|f| f.glyph_width(&l.font, c))
    }

    /// How wide every letter of a text is.
    fn widths(&mut self, text: &str, f: &Fmt, l: &Rc<Look>) -> Vec<f32> {
        if f.size < 0.5 {
            return vec![0.0; text.chars().count()];
        }
        let spaced = |c: char, w: f32| if unseen(c) || w <= 0.0 { 0.0 } else { w + f.spacing + if blank(c) { f.gap } else { 0.0 } };
        if !crate::bidi::has_rtl(text) {
            // the letters come in the order they're written, one for each
            let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(l.font.clone(), Color32::WHITE));
            job.wrap = TextWrapping { max_width: f32::INFINITY, ..Default::default() };
            let g = self.p.layout_job(job);
            let glyphs = g.rows.first().map(|r| &r.row.glyphs[..]).unwrap_or_default();
            if glyphs.len() == text.chars().count() {
                return text.chars().zip(glyphs).map(|(c, g)| spaced(c, g.advance_width)).collect();
            }
        }
        // word by word: which way letters go doesn't change how wide a word is
        let mut out = Vec::with_capacity(text.len());
        for part in text.split_inclusive(' ') {
            let word = part.trim_end_matches(' ');
            if !word.is_empty() {
                let all = self.word(word, l);
                let own: Vec<f32> = word.chars().map(|c| if unseen(c) || c.general_category_group() == GeneralCategoryGroup::Mark { 0.0 } else { self.one(c, l) }).collect();
                let k = all / own.iter().sum::<f32>().max(0.001);
                out.extend(word.chars().zip(own).map(|(c, w)| spaced(c, w * k)));
            }
            if word.len() < part.len() {
                out.push(self.one(' ', l) + f.spacing + f.gap);
            }
        }
        out
    }

    fn para(&mut self, f: &Flow) -> Rc<Para> {
        let key = f as *const Flow;
        if let Some(p) = self.paras.get(&key) {
            return p.clone();
        }
        let texts = || f.items.iter().filter_map(|i| if let Inline::Text { text, .. } = i { Some(text.as_str()) } else { None });
        let rtl = f.rtl.unwrap_or_else(|| texts().find_map(crate::bidi::strong) == Some(true));
        let (start, end) = if rtl { (1, 3) } else { (3, 1) };
        let mut p = Para::default();
        let mut open: Vec<usize> = vec![];
        // empty frames
        let mut empty: Vec<usize> = vec![];
        // the room before the next letter
        let mut lead = 0.0;
        let mut modes = vec![];
        for (i, it) in f.items.iter().enumerate() {
            p.within.push(open.last().copied());
            let (mut look, mut fmt, mut mode) = (None, None, Wrap::Words);
            match it {
                Inline::Open(st, tf) => {
                    lead += edge(st, start);
                    let look = self.look(tf, "x");
                    p.frames.push(Frame { item: i, around: open.last().copied(), letters: p.letters.len()..usize::MAX, look, raise: tf.raise });
                    open.push(p.frames.len() - 1);
                }
                Inline::Close => {
                    if let Some(k) = open.pop() {
                        let Inline::Open(st, _) = &f.items[p.frames[k].item] else { continue };
                        if st.edged() && (p.frames[k].letters.start == p.letters.len() || p.text.ends_with('\n')) {
                            empty.push(p.text.len());
                            p.within[i] = Some(k);
                            p.push(EMPTY, 0.0, i, &mut lead);
                        }
                        p.frames[k].letters.end = p.letters.len();
                        if let Some(l) = p.letters.last_mut().filter(|_| st.edged()) {
                            l.trail += edge(st, end);
                        }
                    }
                }
                Inline::Break => p.push('\n', 0.0, i, &mut 0.0),
                Inline::Text { text, fmt: tf, .. } => {
                    let l = self.look(tf, text);
                    // (what would end a line for the rules of Unicode doesn't in a mail)
                    let text: String = text.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect();
                    for (c, w) in text.chars().zip(self.widths(&text, tf, &l)) {
                        if c == HYPHEN {
                            p.hyphens.push((p.letters.len(), if tf.size < 0.5 { 0.0 } else { self.one('-', &l) }));
                        }
                        p.words |= c != ' ' && !unseen(c);
                        p.push(c, w, i, &mut lead);
                    }
                    (look, fmt, mode) = (Some(l), Some(tf), tf.wrap);
                }
                Inline::Image(_) | Inline::Object(_) => {
                    if let Inline::Image(im) = it {
                        (look, mode) = (Some(self.look(&im.near, "x")), im.near.wrap);
                    }
                    p.things.push(p.letters.len());
                    p.push(THING, 0.0, i, &mut lead);
                }
            }
            p.looks.push(look);
            p.fmts.push(Arc::new(fmt.cloned().unwrap_or_default()));
            modes.push(mode);
        }
        // where lines may begin (an empty frame is no letter: it goes where the next word goes)
        let begin = |w: Wrap| {
            if empty.is_empty() {
                return chances(&p.text, w);
            }
            let (mut plain, mut at) = (String::new(), 0);
            for e in &empty {
                plain.push_str(&p.text[at..*e]);
                at = e + EMPTY.len_utf8();
            }
            plain.push_str(&p.text[at..]);
            let before = |b: usize| empty.iter().enumerate().filter(|(i, e)| **e - i * EMPTY.len_utf8() < b).count();
            chances(&plain, w).into_iter().map(|b| b + before(b) * EMPTY.len_utf8()).collect()
        };
        let some = |w: Wrap| if modes.contains(&w) { begin(w) } else { vec![] };
        let (words, any) = (begin(Wrap::Words), some(Wrap::Letters));
        let whole: Vec<usize> = if p.text.is_ascii() { vec![] } else { p.text.grapheme_indices(true).map(|g| g.0).collect() };
        let (mut words, mut any, mut whole) = (words.into_iter().peekable(), any.into_iter().peekable(), whole.into_iter().peekable());
        let ascii = p.text.is_ascii();
        let mut before = Wrap::Words;
        for l in &mut p.letters {
            let here = |i: &mut std::iter::Peekable<std::vec::IntoIter<usize>>| {
                while i.next_if(|b| *b < l.at).is_some() {}
                i.next_if_eq(&l.at).is_some()
            };
            let (word, letter, start) = (here(&mut words), here(&mut any), ascii || here(&mut whole));
            let mode = modes[l.item];
            // (what mustn't be broken may still begin a line)
            l.may = word && !(mode == Wrap::Never && before == Wrap::Never) || letter && mode == Wrap::Letters;
            l.cut = start && mode != Wrap::Never;
            before = mode;
        }
        // the mail's own line ends. One at the very end begins no line of its own.
        let mut from = 0;
        for k in 0..p.letters.len() {
            if p.text.as_bytes()[p.letters[k].at] == b'\n' {
                p.hard.push(from..k);
                from = k + 1;
            }
        }
        if from < p.letters.len() || p.hard.is_empty() {
            p.hard.push(from..p.letters.len());
        }
        let p = Rc::new(p);
        self.paras.insert(key, p.clone());
        p
    }

    /// The narrowest a paragraph can be without cutting words, and how wide it is without breaks.
    pub(crate) fn measure_flow(&mut self, f: &Flow) -> (f32, f32) {
        let p = self.para(f);
        let (mut min, mut max) = (0.0f32, 0.0f32);
        let mut line = f.indent.px();
        for hard in &p.hard {
            // spaces only count when something follows
            let (mut word, mut spaces, mut n) = (0.0, 0.0, 0);
            for k in hard.clone() {
                let l = &p.letters[k];
                if l.may {
                    (word, spaces, n) = (0.0, 0.0, 0);
                }
                let own = l.lead + l.trail;
                if p.space(k) {
                    spaces += l.w + own;
                    line += l.w + own;
                    continue;
                }
                let (least, most, loose) = match &f.items[l.item] {
                    Inline::Image(im) => {
                        // (one that gets smaller with its column doesn't keep that from being narrow)
                        let w = self.image_size(im, None).0.x;
                        (if [im.w, im.max_w].iter().flatten().any(|l| !matches!(l, crate::css::Len::Px(_))) { 0.0 } else { w }, w, false)
                    }
                    Inline::Object(b) => {
                        let (a, b) = self.measure(b);
                        (a, b, false)
                    }
                    Inline::Text { fmt, .. } => {
                        n += 1;
                        (l.w, l.w, l.cut && (fmt.wrap == Wrap::Letters || fmt.wrap == Wrap::Loose && (!self.tight || n > LONG)))
                    }
                    _ => (0.0, 0.0, false),
                };
                word = if loose { least + own } else { word + spaces + least + own };
                spaces = 0.0;
                line += most + own;
                min = min.max(word);
                max = max.max(line);
            }
            line = 0.0;
        }
        // (browsers count in 64ths of a pixel, and round up)
        (whole(min), whole(max))
    }

    /// How narrow a paragraph can be made without breaking its words. Only very long ones (that's
    /// addresses) are broken, and pictures get smaller.
    pub(crate) fn least_flow(&mut self, f: &Flow) -> f32 {
        let p = self.para(f);
        let mut min = 0.0f32;
        for hard in &p.hard {
            let (mut word, mut spaces, mut n) = (0.0, 0.0, 0);
            for k in hard.clone() {
                let l = &p.letters[k];
                if l.may {
                    (word, spaces, n) = (0.0, 0.0, 0);
                }
                let own = l.lead + l.trail;
                if p.space(k) {
                    spaces += l.w + own;
                    continue;
                }
                let w = match &f.items[l.item] {
                    Inline::Image(im) => self.image_size(im, None).0.x.min(16.0),
                    Inline::Object(b) => self.least(b),
                    Inline::Text { fmt, .. } => {
                        n += 1;
                        if l.cut && (n > LONG || fmt.wrap == Wrap::Letters) {
                            (word, spaces) = (0.0, 0.0);
                        }
                        l.w
                    }
                    _ => 0.0,
                };
                word += spaces + w + own;
                spaces = 0.0;
                min = min.max(word);
            }
        }
        whole(min)
    }

    fn thing(&mut self, it: &Inline, w: f32, on: Ground) -> Thing {
        match it {
            Inline::Image(im) => {
                let (size, item) = self.picture(im, w, on);
                Thing { size, base: size.y, items: vec![item] }
            }
            Inline::Object(b) => {
                let (own, m) = self.own_width(b, w);
                let (s, items, bases) = self.apart(|l| l.alone(b, At { x: m[3], y: m[0], w: own, full: w, own: true }, on, 0.0));
                let size = vec2(s.x + m[1] + m[3], s.y + m[0] + m[2]);
                // a box stands on the line with its last line of text, a table with its first
                let base = match b {
                    Block::Box { st, .. } if st.clip => None,
                    Block::Box { .. } => bases.last,
                    _ => bases.first,
                };
                Thing { size, base: base.unwrap_or(size.y), items }
            }
            _ => Thing { size: Vec2::ZERO, base: 0.0, items: vec![] },
        }
    }

    /// Lays out a paragraph. Returns how high it is.
    pub(crate) fn flow(&mut self, f: &Flow, x: f32, y: f32, w: f32, on: Ground) -> f32 {
        let p = self.para(f);
        self.count += 1;
        let strut = self.look(&f.strut, "x");
        let least = if f.strut.size == 0.0 && f.strut.lh == Some(0.0) { (0.0, 0.0) } else { (strut.above, strut.below) };
        let mut s = Set { f, p: &p, wide: p.letters.iter().map(|l| l.w).collect(), things: vec![], grounds: vec![], links: vec![], on, para: self.count, strut, least };
        for k in &p.things {
            let t = self.thing(&f.items[p.letters[*k].item], w, on);
            s.wide[*k] = t.size.x;
            s.things.push(Some(t));
        }
        for fr in &p.frames {
            let outer = fr.around.map_or(on, |a| s.grounds[a]);
            let g = if let Inline::Open(st, _) = &f.items[fr.item] { self.ground(st, outer) } else { outer };
            s.grounds.push(g);
        }
        s.links = f.items.iter().map(|i| if let Inline::Text { link: Some(l), .. } = i { Some(self.link(l)) } else { None }).collect();
        let mut cy = y;
        let mut indent = f.indent.of(w);
        for hard in &p.hard {
            let start = p.at(hard.start);
            let text = &p.text[start..p.at(hard.end)];
            let rtl = f.rtl.unwrap_or_else(|| crate::bidi::starts_rtl(text));
            let order = (rtl || crate::bidi::has_rtl(text)).then(|| BidiInfo::new(text, Some(if rtl { Level::rtl() } else { Level::ltr() })));
            let align = f.align.unwrap_or(if rtl { Align::Max } else { Align::Min });
            if hard.is_empty() {
                let (up, down) = s.least;
                self.stand(cy + up);
                if p.words {
                    // (nothing to see, but it's there when the text is copied)
                    let at = pos2(if rtl { x + w } else { x }, cy);
                    self.items.push(Item::Line(Box::new(TextLine { para: s.para, hard: true, ..TextLine::new(Rect::from_min_size(at, vec2(0.0, up + down))) })));
                }
                cy += up + down;
                indent = 0.0;
                continue;
            }
            let mut from = hard.start;
            while from < hard.end {
                let mut tall = (s.least.0 + s.least.1).max(1.0);
                let (left, room, fit, reach) = loop {
                    let (l, r, next) = self.band(cy, tall, x, w);
                    let room = r - l - indent;
                    let Some(fit) = p.fill(&s.wide, from..hard.end, room, next.is_some() && r - l < w - 0.5) else {
                        // no room beside a float
                        cy = next.unwrap_or(cy);
                        continue;
                    };
                    let reach = s.reach(from..fit.end);
                    if next.is_none() || reach.0 + reach.1 <= tall + 0.01 {
                        break (l, room, fit, reach);
                    }
                    tall = reach.0 + reach.1;
                };
                let to = fit.to;
                let last = to >= hard.end;
                self.row(&mut s, Row { from, fit, last, rtl, order: order.as_ref(), start, align, x: if rtl { left } else { left + indent }, room, y: cy, reach });
                cy += reach.0 + reach.1;
                from = to;
                indent = 0.0;
            }
        }
        cy - y
    }

    /// Notes where the letters of a line stand.
    pub(crate) fn stand(&mut self, base: f32) {
        self.bases = merge(self.bases, Bases { first: Some(base), last: Some(base) });
    }

    /// Places a line.
    fn row(&mut self, s: &mut Set, r: Row) {
        let (p, f) = (s.p, s.f);
        let base = r.y + r.reach.0;
        if !f.pic {
            self.stand(base);
        }
        // what's too much for a line that ends in "…"
        let (mut end, mut used, mut dots) = (r.fit.end, r.fit.used, 0.0);
        if f.cut && used > r.room + HAIR {
            dots = self.one('…', &s.strut);
            (end, used) = (r.from, 0.0);
            while end < r.fit.end {
                let l = &p.letters[end];
                let w = l.lead + s.wide[end] + l.trail;
                if used + w > r.room - dots + HAIR {
                    break;
                }
                used += w;
                end += 1;
            }
            used += dots;
        }
        // as wide as the room, but not at the end of a paragraph
        let spaces: Vec<usize> = if f.full && !r.last && dots == 0.0 { (r.from..end).filter(|k| blank(p.letter(*k))).collect() } else { vec![] };
        let more = (r.room - used).max(0.0) / spaces.len().max(1) as f32;
        for k in &spaces {
            s.wide[*k] += more;
            used += more;
        }
        // the pieces from left to right
        let mut pieces: Vec<Piece> = vec![];
        let mut add = |letters: Range<usize>, rtl: bool| {
            let first = pieces.len();
            let mut k = letters.start;
            while k < letters.end {
                let item = p.letters[k].item;
                let e = (k..letters.end).find(|e| p.letters[*e].item != item).unwrap_or(letters.end);
                pieces.push(Piece { letters: k..e, item, rtl, x: 0.0, w: s.wide[k..e].iter().sum() });
                k = e;
            }
            if rtl {
                pieces[first..].reverse();
            }
        };
        match r.order.and_then(|o| Some((o, o.paragraphs.first()?))) {
            Some((o, para)) if r.from < end => {
                let (levels, runs) = o.visual_runs(para, p.at(r.from) - r.start..p.at(end) - r.start);
                for run in runs {
                    let rtl = levels[run.start].is_rtl();
                    add(p.letter_at(r.start + run.start)..p.letter_at(r.start + run.end), rtl);
                }
            }
            _ => add(r.from..end, false),
        }
        if r.fit.hyphen > 0.0 {
            if let Some(pc) = pieces.iter_mut().find(|pc| pc.letters.end == end) {
                pc.w += r.fit.hyphen;
            }
        }
        // the frames they're in
        let mut frames: Vec<Reach> = vec![];
        if !p.frames.is_empty() {
            for (n, pc) in pieces.iter().enumerate() {
                for k in p.chain(pc.item) {
                    match frames.iter_mut().find(|e| e.frame == k) {
                        Some(e) => e.last = n,
                        None => frames.push(Reach { frame: k, first: n, last: n, x: (0.0, 0.0) }),
                    }
                }
            }
            // (one that's inside another began later)
            frames.sort_by_key(|e| e.frame);
        }
        let style = |k: usize| if let Inline::Open(st, _) = &f.items[p.frames[k].item] { &**st } else { unreachable!() };
        // whether a frame's left or right end is in this line
        let ends = |k: usize, left: bool| {
            let l = &p.frames[k].letters;
            if left != r.rtl { l.start >= r.from } else { l.end <= if dots > 0.0 { end } else { r.fit.to } }
        };
        let spare = (r.room - used).max(0.0);
        let left = r.x + spare * r.align.to_factor();
        let mut cx = left + if r.rtl { dots } else { 0.0 };
        for (n, pc) in pieces.iter_mut().enumerate() {
            for e in frames.iter_mut().filter(|e| e.first == n) {
                let (st, there) = (style(e.frame), ends(e.frame, true));
                cx += if there { st.margin[3].px() } else { 0.0 };
                e.x.0 = cx;
                cx += if there { st.border[3].w + st.pad[3].px() } else { 0.0 };
            }
            pc.x = cx;
            cx += pc.w;
            for e in frames.iter_mut().rev().filter(|e| e.last == n) {
                let (st, there) = (style(e.frame), ends(e.frame, false));
                cx += if there { st.border[1].w + st.pad[1].px() } else { 0.0 };
                e.x.1 = cx;
                cx += if there { st.margin[1].px() } else { 0.0 };
            }
        }
        for e in &frames {
            let st = style(e.frame);
            let Frame { look, raise, .. } = &p.frames[e.frame];
            let (top, bottom) = (st.border[0].w + st.pad[0].px(), st.border[2].w + st.pad[2].px());
            let rect = Rect::from_min_max(pos2(e.x.0, base - raise - look.up - top), pos2(e.x.1, base - raise + look.down + bottom));
            // where it goes on in another line it has no end
            let (a, b) = (ends(e.frame, true), ends(e.frame, false));
            let on = |there: bool, k: usize| if there { st.radius[k] } else { [Len::ZERO; 2] };
            let radius = [on(a, 0), on(b, 1), on(b, 2), on(a, 3)];
            let mut sides = st.border;
            if !a {
                sides[3] = Edge::default();
            }
            if !b {
                sides[1] = Edge::default();
            }
            let on = p.frames[e.frame].around.map_or(s.on, |a| s.grounds[a]);
            self.dress(st, rect, sides, Round::of(&radius, rect), on);
        }
        for (n, k) in p.things.iter().enumerate() {
            let Some(pc) = pieces.iter().find(|pc| pc.letters.start == *k) else { continue };
            let Some(t) = s.things[n].take() else { continue };
            let half = s.around(pc.item).half;
            let top = match valign_of(&f.items[pc.item]) {
                VAlign::Top => r.y,
                VAlign::Bottom => r.y + r.reach.0 + r.reach.1 - t.size.y,
                VAlign::Middle => base - half - t.size.y / 2.0,
                VAlign::Line => base - t.size.y / 2.0,
                VAlign::Baseline => base - t.base,
                VAlign::Up(by) => base - by - t.base,
            };
            self.items.extend(t.items.into_iter().map(|mut i| {
                i.shift(vec2(pc.x, top));
                i
            }));
        }
        if !p.words {
            return;
        }
        let bytes = |l: &Range<usize>| p.at(l.start)..p.at(l.end);
        let drawn = |fmt: &Fmt| fmt.size >= 0.5 && fmt.fade > 0.0;
        let height = r.reach.0 + r.reach.1;
        let mut t = TextLine {
            text: p.text[bytes(&(r.from..r.fit.end))].to_string(),
            wide: s.wide[r.from..r.fit.end].to_vec(),
            tail: r.fit.to - r.fit.end,
            para: s.para,
            hard: r.last,
            ..TextLine::new(Rect::from_min_max(pos2(left, r.y), pos2(cx.max(left), r.y + height)))
        };
        // all letters of a line stand on one line, however big they are
        let at = pieces.iter().filter(|pc| matches!(f.items[pc.item], Inline::Text { .. })).filter_map(|pc| p.looks[pc.item].as_ref().map(|l| Self::base_of(&p.fmts[pc.item], l))).fold(0.0, f32::max);
        // where a job began and ended, and the room between its letters
        let mut job: Option<(f32, f32, f32, LayoutJob)> = None;
        for pc in &pieces {
            let (fmt, link) = (&p.fmts[pc.item], s.links[pc.item]);
            t.spans.push(Span { x: (pc.x, pc.x + pc.w), letters: pc.letters.start - r.from..pc.letters.end - r.from, rtl: pc.rtl, link, look: fmt.clone() });
            let (Inline::Text { .. }, Some(look)) = (&f.items[pc.item], &p.looks[pc.item]) else { continue };
            if !drawn(fmt) {
                continue;
            }
            let mut on = p.within[pc.item].map_or(s.on, |k| s.grounds[k]);
            if let Some(b) = fmt.bg {
                t.under.push((Rect::from_min_max(pos2(pc.x, base - fmt.raise - look.up), pos2(pc.x + pc.w, base - fmt.raise + look.down)), self.v.faint(b, fmt.fade, on)));
                let under = on.color.unwrap_or(self.v.page_bg);
                on = Ground { color: Some(under.blend(b)), lost: false, far: self.v.fading(on, fmt.fade).far };
            }
            let color = self.v.faint(self.v.color(fmt.color, on, link.is_some()), fmt.fade, on);
            // (where the room between words isn't the font's, they're put down one by one)
            let words = if spaces.is_empty() && fmt.gap == 0.0 { vec![pc.letters.clone()] } else { p.words_of(pc.letters.clone()) };
            for w in words {
                let mut text: String = p.text[bytes(&w)].chars().filter(|c| !unseen(*c)).collect();
                if r.fit.hyphen > 0.0 && w.end == end {
                    text.push('-');
                }
                if text.is_empty() || color.a() == 0 {
                    continue;
                }
                let (before, own): (f32, f32) = (s.wide[pc.letters.start..w.start].iter().sum(), s.wide[w.clone()].iter().sum());
                let own = if w.end == pc.letters.end { pc.w - before } else { own };
                let x = if pc.rtl { pc.x + pc.w - before - own } else { pc.x + before };
                // text goes on where the last piece ended
                if job.as_ref().is_none_or(|j| (j.1 - x).abs() > 0.01 || j.2 != fmt.spacing) {
                    t.jobs.extend(job.take().map(|j| (pos2(j.0, base - at), j.3)));
                }
                let j = job.get_or_insert_with(|| (x, x, fmt.spacing, line_job()));
                crate::bidi::push_run(&mut j.3, &text, &self.dressed(fmt, look, at, color), pc.rtl);
                j.1 = x + own;
            }
            if fmt.underline || fmt.strike || fmt.over {
                let color = self.v.faint(self.v.color(fmt.line_color.or(fmt.color), on, link.is_some()), fmt.fade, on);
                let thick = (fmt.size / 10.0).max(1.0);
                // how far below the line the letters stand on, and where it has gaps
                let mut line = |top: f32, up: bool, gaps: &[(f32, f32)]| {
                    let second = if up { -thick - 1.0 } else { thick + 1.0 };
                    for y in if fmt.line == Dash::Double { vec![top, top + second] } else { vec![top] } {
                        ruled(pc.x, pc.w, base + y, thick, fmt.line, gaps, |r| t.over.push((r, color)));
                    }
                };
                if fmt.underline {
                    let top = (fmt.size / 20.0).ceil().max(1.0);
                    let bottom = top + if fmt.line == Dash::Double { 2.0 * thick + 1.0 } else { thick };
                    let (mut gaps, mut x) = (vec![], pc.x);
                    let size = look.font.size;
                    for k in pc.letters.clone() {
                        let (own, c) = (s.wide[k], p.letter(k));
                        let left = if pc.rtl { 2.0 * pc.x + pc.w - x - own } else { x };
                        if let Some((a, b)) = crate::fonts::crosses(&look.font.family, c, (top + fmt.raise + 0.5) / size, (bottom + fmt.raise - 0.5) / size) {
                            gaps.push((left + a * size - thick, left + b * size + thick));
                        }
                        x += own;
                    }
                    if pc.rtl {
                        gaps.reverse();
                    }
                    line(top, false, &gaps);
                }
                if fmt.strike {
                    line(-fmt.raise - look.up / 3.0 - thick / 2.0, false, &[]);
                }
                if fmt.over {
                    line(-fmt.raise - look.up - thick.floor(), true, &[]);
                }
            }
        }
        t.jobs.extend(job.map(|j| (pos2(j.0, base - at), j.3)));
        if dots > 0.0 {
            // the letters that aren't seen still belong to the text
            let x = if r.rtl { left } else { cx };
            t.wide[end - r.from..].fill(0.0);
            t.spans.push(Span { x: (x, x), letters: end - r.from..r.fit.end - r.from, rtl: r.rtl, link: None, look: Arc::new(f.strut.clone()) });
            if drawn(&f.strut) {
                let at = Self::base_of(&f.strut, &s.strut);
                let color = self.v.faint(self.v.color(f.strut.color, s.on, false), f.strut.fade, s.on);
                let mut j = line_job();
                crate::bidi::push(&mut j, "…", &self.dressed(&f.strut, &s.strut, at, color));
                t.jobs.push((pos2(x, base - at), j));
                t.rect.max.x = t.rect.max.x.max(x + dots);
            }
        }
        self.items.push(Item::Line(Box::new(t)));
    }
}

/// A line under, through or above words. `gaps`: where it's left out, from left to right.
fn ruled(x: f32, w: f32, y: f32, thick: f32, look: Dash, gaps: &[(f32, f32)], mut put: impl FnMut(Rect)) {
    // (full pixels only; lines that aren't solid are around where the middle of it would be)
    let mut part = |a: f32, b: f32| {
        let mut at = a;
        for (from, to) in gaps.iter().chain([&(b, b)]) {
            let to_ = from.min(b);
            if to_ - at > 0.0 {
                let (top, high) = match look {
                    Dash::Dashed | Dash::Dotted => {
                        let n = thick.round();
                        let mid = (y + (thick / 2.0).max(0.5)).floor() + if n % 2.0 == 1.0 { 0.5 } else { 0.0 };
                        (mid - n / 2.0, n)
                    }
                    _ => (y.round(), thick.floor()),
                };
                put(Rect::from_min_size(pos2(at, top), vec2(to_ - at, high)));
            }
            at = at.max(*to);
        }
    };
    match look {
        Dash::Dashed | Dash::Dotted => {
            let (on, off, n) = rhythm(&Edge { w: thick.round(), dash: look, color: Color32::BLACK }, w, false);
            for i in 0..n {
                let a = x + i as f32 * (on + off);
                part(a, (a + on).min(x + w));
            }
        }
        _ => part(x, x + w),
    }
}

/// A line whose letters egui puts one after the other, whatever there's room for.
pub(crate) fn line_job() -> LayoutJob {
    LayoutJob { wrap: TextWrapping { max_width: f32::INFINITY, ..Default::default() }, ..Default::default() }
}

impl Set<'_> {
    /// The looks of the letters a picture or a box is among.
    fn around(&self, item: usize) -> &Look {
        self.p.looks[item].as_ref().or(self.p.within[item].map(|k| &self.p.frames[k].look)).unwrap_or(&self.strut)
    }

    /// How far a line reaches above and below the line its letters stand on.
    fn reach(&self, letters: Range<usize>) -> (f32, f32) {
        let (mut up, mut down) = self.least;
        // what's put at the top or at the bottom of the line
        let (mut top, mut bottom) = (0.0f32, 0.0f32);
        let mut last = usize::MAX;
        for k in letters {
            let i = self.p.letters[k].item;
            if std::mem::replace(&mut last, i) == i {
                continue;
            }
            if let Some(l) = &self.p.looks[i] {
                let raise = self.p.fmts[i].raise;
                (up, down) = (up.max(l.above + raise), down.max(l.below - raise));
            }
            let mut around = self.p.within[i];
            while let Some(f) = around.map(|k| &self.p.frames[k]) {
                (up, down) = (up.max(f.look.above + f.raise), down.max(f.look.below - f.raise));
                around = f.around;
            }
            let Some(t) = self.p.things.binary_search(&k).ok().and_then(|n| self.things[n].as_ref()) else { continue };
            let h = t.size.y;
            let (a, b) = match valign_of(&self.f.items[i]) {
                VAlign::Top => {
                    top = top.max(h);
                    continue;
                }
                VAlign::Bottom => {
                    bottom = bottom.max(h);
                    continue;
                }
                VAlign::Middle => {
                    let half = self.around(i).half;
                    (h / 2.0 + half, h / 2.0 - half)
                }
                VAlign::Line => (h / 2.0, h / 2.0),
                VAlign::Baseline => (t.base, h - t.base),
                VAlign::Up(by) => (t.base + by, h - t.base - by),
            };
            (up, down) = (up.max(a), down.max(b));
        }
        down = down.max(top - up);
        up = up.max(bottom - down);
        (up, down)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paragraphs laid out in a room `w` letters wide, all letters being equally wide: their lines
    /// as they're read (with the spaces at their ends, and `/` where the mail ends a line).
    fn lines(html: &str, w: f32) -> Vec<String> {
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let doc = crate::html::parse(&format!("<div style='font:20px Consolas'>{html}</div>"));
        let blocks = crate::render::Compiler::new(&doc.css, None).compile(&doc.root);
        let mut out = vec![];
        let mut full = ctx.run_ui(Default::default(), |ui| {
            let p = ui.painter().clone();
            let one = p.fonts_mut(|f| f.glyph_width(&FontId::new(20.0, crate::fonts::face(crate::fonts::MONO, 400, false, "a").0), 'a'));
            let mut pics = crate::images::Images::new(ui.ctx());
            let mut v = crate::layout::View::plain(&mut pics);
            let laid = Lay::run(p, &mut v, &blocks, false, &mut Default::default(), w * one);
            out = laid.lines().map(|t| {
                // no line is wider than it may be
                assert!(t.rect.width() <= w * one + 0.1 || t.text.trim().chars().count() < 2 || html.contains("nowrap"), "{:?} {}", t.text, t.rect.width() / one);
                format!("{}{}{}", t.text, " ".repeat(t.tail), if t.hard { "/" } else { "" })
            }).collect();
        });
        full.textures_delta.clear();
        out
    }

    #[test]
    fn as_wide_as_it_may_be() {
        // the space behind the last word doesn't count
        assert_eq!(lines("one two six", 7.0), ["one two ", "six/"]);
        assert_eq!(lines("one two six", 6.9), ["one ", "two ", "six/"]);
        // a word that's too long goes on in the next line
        assert_eq!(lines("a verylongword b", 5.0), ["a ", "veryl", "ongwo", "rd b/"]);
        assert_eq!(lines("well-known? yes", 5.0), ["well-", "known", "? yes/"]);
        // … but not where it mustn't, and what may be broken before it is
        assert_eq!(lines("aa <span style='white-space:nowrap'>bb cc dd</span> ee", 6.0), ["aa ", "bb cc dd ", "ee/"]);
        assert_eq!(lines("aa <span style='word-break:break-all'>bbbbbbbb</span>", 6.0), ["aa bbb", "bbbbb/"]);
        // lines the mail breaks itself
        assert_eq!(lines("ab cd<br>ef gh<br><br>x<br>", 4.0), ["ab ", "cd/", "ef ", "gh/", "/", "x/"]);
        // Hebrew, also with a long link in it
        assert_eq!(lines("אחת שתיים", 5.0), ["אחת ", "שתיים/"]);
        let l = lines("קישור: https://example.com/abcdefghijklmnop", 12.0);
        assert!(l.len() >= 4 && l[0] == "קישור: " && l.concat() == "קישור: https://example.com/abcdefghijklmnop/", "{l:?}");
    }
}
