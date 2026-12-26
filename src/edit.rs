//! Text boxes that get Hebrew and mixed text right and, for the message being written, fonts of
//! several sizes, lists, alignment, quotes and pictures.
//!
//! egui's text box finds its cursor through `galley.rows[..].glyphs[i]` = the i-th *logical*
//! character, and takes it that those go from left to right. So here the text is laid out in the
//! order it's seen in (the right picture), and then every row's glyph list is replaced with one
//! glyph per logical character whose x is where the cursor goes *before* that character: its left
//! edge, or its right edge in right-to-left text. Where the letters really are is in [`Signs`].
//! Plain left-to-right text is left to egui.

use crate::bidi::{Order, has_rtl, push, push_run, starts_rtl, strong};
use egui::epaint::text::{ByteIndex, CharIndex, LayoutSection};
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Align, Color32, FontFamily, FontId, Galley, Rect, TextFormat, Vec2, pos2, vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use unicode_segmentation::UnicodeSegmentation;

/// The character that stands for a picture.
const PIC: char = '\u{fffc}';

/// How one line (up to a newline) of a text box is set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    pub align: Option<Align>,
    /// how far from its side it starts
    pub indent: f32,
    /// how many characters at its start go before that (a list item's bullet)
    pub hang: usize,
    /// right to left, where its letters don't say so themselves
    pub rtl: Option<bool>,
    /// how many quotes it's in: a line is drawn next to each
    pub quote: usize,
}

/// How a text looks.
#[derive(Clone, Default)]
pub struct Looks {
    /// where nothing else is said, and on a line with nothing on it
    pub base: Option<TextFormat>,
    /// the formats in it, …
    pub formats: Vec<TextFormat>,
    /// … and which of them each character has. None: they're all `base`.
    pub chars: Vec<u16>,
    /// one for each line, or none
    pub lines: Vec<Line>,
    /// which characters are pictures, and how big they're shown
    pub pictures: Vec<(usize, Vec2)>,
    /// laid out here even if egui could do it (then [`Shown::lines`] works)
    pub own: bool,
    /// what's selected stays marked without the focus: a menu or a dialog is working on it
    pub hold: bool,
}

impl Looks {
    /// The number of a format, for `chars`.
    pub fn number(&mut self, f: TextFormat) -> u16 {
        let i = self.formats.iter().position(|x| *x == f).unwrap_or_else(|| {
            self.formats.push(f);
            self.formats.len() - 1
        });
        i as u16
    }

    /// What character `i` looks like.
    pub fn format(&self, i: usize) -> Option<&TextFormat> {
        self.formats.get(*self.chars.get(i)? as usize)
    }

    /// Whether it takes more than egui's own layout.
    fn needs_more(&self, ui: &egui::Ui, text: &str, font: &FontId) -> bool {
        if self.own || has_rtl(text) || !self.pictures.is_empty() || self.lines.iter().any(|l| *l != Line::default()) {
            return true;
        }
        let base = face(ui, font);
        self.formats.iter().any(|f| face(ui, &f.font_id) != base)
    }
}

/// How high above and below the line a font goes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Face {
    ascent: f32,
    height: f32,
}

#[derive(Default)]
struct Sizes {
    scale: f32,
    fonts: HashMap<(u32, FontFamily), (Face, HashMap<String, f32>)>,
}

thread_local! {
    /// What was measured already: a long text asks for every letter in every frame.
    static SIZES: RefCell<Sizes> = RefCell::default();
}

fn with_font<R>(ui: &egui::Ui, font: &FontId, f: impl FnOnce(&Face, &mut HashMap<String, f32>) -> R) -> R {
    SIZES.with_borrow_mut(|s| {
        if s.scale != ui.pixels_per_point() {
            *s = Sizes { scale: ui.pixels_per_point(), ..Default::default() };
        }
        let key = (font.size.to_bits(), font.family.clone());
        if !s.fonts.contains_key(&key) {
            let g = ui.fonts_mut(|x| x.layout_no_wrap("x".into(), font.clone(), Color32::WHITE));
            let x = g.rows.first().and_then(|r| r.glyphs.first()).map_or(Face { ascent: font.size, height: font.size * 1.2 }, |g| Face { ascent: g.font_ascent, height: g.font_height });
            s.fonts.insert(key.clone(), (x, HashMap::new()));
        }
        let (face, widths) = s.fonts.get_mut(&key).unwrap();
        f(face, widths)
    })
}

fn face(ui: &egui::Ui, font: &FontId) -> Face {
    with_font(ui, font, |f, _| *f)
}

/// How wide a letter is (or an emoji, which can be several characters).
fn sign_width(ui: &egui::Ui, font: &FontId, s: &str) -> f32 {
    with_font(ui, font, |_, all| {
        if let Some(w) = all.get(s) {
            return *w;
        }
        let w = ui.fonts_mut(|x| x.layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE)).size().x;
        all.insert(s.to_owned(), w);
        w
    })
}

/// How far below the baseline a row of this format goes.
fn below(ui: &egui::Ui, f: &TextFormat) -> f32 {
    let x = face(ui, &f.font_id);
    0.5 * (f.line_height.unwrap_or(x.height) + x.height) - x.ascent
}

/// Which lines go right to left: by their first letter. One without letters goes on like the one
/// before it. `set`: lines that were told which way to go.
pub fn directions<'a>(text: &'a str, set: impl Fn(usize) -> Option<bool>) -> Vec<bool> {
    let mut last = starts_rtl(text);
    text.split('\n')
        .enumerate()
        .map(|(i, l)| {
            last = set(i).or_else(|| strong(l)).unwrap_or(last);
            last
        })
        .collect()
}

/// Room for the line next to a quote, like Gmail's 0.8ex + 1px + 1ex.
const QUOTE: f32 = 13.0;

/// A character of a row, or several that are one sign (a hand with a skin color, a letter with its
/// vowel points), and where it is.
#[derive(Clone, Copy, Debug)]
struct Sign {
    /// its characters' numbers in the row
    from: usize,
    to: usize,
    left: f32,
    right: f32,
    rtl: bool,
}

impl Sign {
    /// Its edge where reading it begins, …
    fn start(&self) -> f32 {
        if self.rtl { self.right } else { self.left }
    }
    /// … and where it ends.
    fn end(&self) -> f32 {
        if self.rtl { self.left } else { self.right }
    }
}

/// The signs of a row in the order they're read in, and which way the row goes.
#[derive(Clone, Debug, Default)]
struct Signs {
    all: Vec<Sign>,
    rtl: bool,
}

impl Signs {
    /// Those of a row that egui laid out by itself: it goes from left to right.
    fn of(row: &egui::epaint::text::PlacedRow) -> Signs {
        let at = |k: usize| row.pos.x + row.x_offset(CharIndex(k));
        let chars: String = row.glyphs.iter().map(|g| g.chr).collect();
        let mut to = 0;
        let sign = |s: &str| {
            let from = to;
            to += s.chars().count();
            Sign { from, to, left: at(from), right: at(to), rtl: false }
        };
        Signs { all: chars.graphemes(true).map(sign).collect(), rtl: false }
    }
}

/// Where the letters of row `r` are. `rows`: see [`Extra::rows`].
fn signs(g: &Galley, rows: &[Arc<Signs>], r: usize) -> Option<Arc<Signs>> {
    rows.get(r).cloned().or_else(|| g.rows.get(r).map(|row| Arc::new(Signs::of(row))))
}

/// What's on a laid out text besides the letters, in the galley's coordinates.
#[derive(Default)]
struct Extra {
    /// where every row's letters are (none of a text that egui laid out by itself)
    rows: Vec<Arc<Signs>>,
    pictures: Vec<(usize, Rect)>,
    bars: Vec<Rect>,
}

struct Row {
    a: usize,
    b: usize,
    first: bool,
}

/// A part of a row that's all in one format, or a picture.
struct Piece {
    a: usize,
    b: usize,
    pic: Option<Vec2>,
}

/// One line (up to a newline), and all that its layout depends on.
struct Src<'a> {
    text: &'a str,
    /// each character's format, or none
    chars: &'a [u16],
    formats: &'a [TextFormat],
    base: &'a TextFormat,
    /// how high it is with nothing on it
    empty: &'a TextFormat,
    /// by their places in this line
    pictures: Vec<(usize, Vec2)>,
    set: Line,
    rtl: bool,
    width: f32,
    multiline: bool,
}

impl Src<'_> {
    /// Two lines with the same number look the same. (`codes`: what stands for each format.)
    fn key(&self, codes: &[u64], ppp: f32) -> u64 {
        let mut h = DefaultHasher::new();
        self.text.hash(&mut h);
        for same in self.chars.chunk_by(|a, b| a == b) {
            (same.len(), codes[same[0] as usize]).hash(&mut h);
        }
        for (i, size) in &self.pictures {
            (i, size.x.to_bits(), size.y.to_bits()).hash(&mut h);
        }
        (self.base, self.empty, self.rtl, self.multiline, self.width.to_bits(), ppp.to_bits()).hash(&mut h);
        (self.set.align, self.set.indent.to_bits(), self.set.hang, self.set.quote).hash(&mut h);
        h.finish()
    }
}

/// A line that's laid out, in its own coordinates.
struct Laid {
    galley: Arc<Galley>,
    extra: Extra,
    /// how far to the right it goes
    far: f32,
}

/// The lines of the texts on screen. What's typed changes one of them, and a long text has
/// hundreds.
#[derive(Default)]
struct Kept {
    /// see [`crate::fonts::atlas`]
    atlas: u32,
    /// by their [`Src::key`], and in which pass they were last there
    lines: HashMap<u64, (u64, Arc<Laid>)>,
}

/// Lays `text` out for a text box.
fn lay(ui: &egui::Ui, text: &str, font: &FontId, color: Color32, width: f32, multiline: bool, looks: &Looks, extra: &mut Extra) -> Arc<Galley> {
    *extra = Extra::default();
    let base = looks.base.clone().unwrap_or_else(|| TextFormat::simple(font.clone(), color));
    if !looks.needs_more(ui, text, font) {
        let mut job = LayoutJob::default();
        let mut at = 0;
        for same in looks.chars.chunk_by(|a, b| a == b) {
            let len: usize = text[at..].chars().take(same.len()).map(char::len_utf8).sum();
            push(&mut job, &text[at..at + len], &looks.formats[same[0] as usize]);
            at += len;
        }
        if at < text.len() || job.sections.is_empty() {
            push(&mut job, &text[at..], &base);
        }
        job.wrap.max_width = if multiline { width } else { f32::INFINITY };
        job.keep_trailing_whitespace = true;
        return ui.fonts_mut(|f| f.layout_job(job));
    }
    let width = if width.is_finite() && width > 1.0 { width } else { 0.0 };
    let ppp = ui.pixels_per_point();
    let kept = ui.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Kept>>>(egui::Id::new("laid out lines")).clone());
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    let (pass, atlas) = (ui.ctx().cumulative_pass_nr(), crate::fonts::atlas(ui.ctx()));
    if kept.atlas != atlas {
        *kept = Kept { atlas, ..Default::default() };
    }
    let codes: Vec<u64> = looks
        .formats
        .iter()
        .map(|f| {
            let mut h = DefaultHasher::new();
            f.hash(&mut h);
            h.finish()
        })
        .collect();
    let dirs = directions(text, |i| looks.lines.get(i).and_then(|l| l.rtl));
    let mut all: Vec<(usize, Arc<Laid>)> = vec![];
    let mut a = 0;
    for (n, line) in text.split('\n').enumerate() {
        let b = a + line.chars().count();
        let src = Src {
            text: line,
            chars: looks.chars.get(a..b).unwrap_or(&[]),
            formats: &looks.formats,
            base: &base,
            // (a line with nothing on it is as high as its newline says)
            empty: looks.format(a).or(a.checked_sub(1).and_then(|k| looks.format(k))).unwrap_or(&base),
            pictures: looks.pictures.iter().filter(|p| (a..b).contains(&p.0)).map(|p| (p.0 - a, p.1)).collect(),
            set: looks.lines.get(n).copied().unwrap_or_default(),
            rtl: dirs[n],
            width,
            multiline,
        };
        let l = kept.lines.entry(src.key(&codes, ppp)).or_insert_with(|| (pass, Arc::new(lay_line(ui, &src))));
        l.0 = pass;
        all.push((a, l.1.clone()));
        a = b + 1;
    }
    if kept.lines.len() > 3 * all.len() + 200 {
        kept.lines.retain(|_, l| l.0 + 2 >= pass);
    }

    // one below the other
    let galleys: Vec<Arc<Galley>> = all.iter().map(|l| l.1.galley.clone()).collect();
    let mut g = Galley::concat(Arc::new(LayoutJob::single_section(text.to_owned(), base)), &galleys, ppp);
    let mut far = width;
    let mut row = 0;
    for (a, l) in &all {
        let down = vec2(0.0, g.rows[row].pos.y - l.galley.rows[0].pos.y);
        extra.pictures.extend(l.extra.pictures.iter().map(|(i, r)| (a + i, r.translate(down))));
        extra.bars.extend(l.extra.bars.iter().map(|r| r.translate(down)));
        extra.rows.extend(l.extra.rows.iter().cloned());
        far = far.max(l.far);
        row += l.galley.rows.len();
    }
    let bottom = g.rows.last().map_or(0.0, |r| r.pos.y + r.row.size.y);
    g.rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(far, bottom));
    g.mesh_bounds = g.rect.union(g.mesh_bounds);
    Arc::new(g)
}

/// Lays out one line.
fn lay_line(ui: &egui::Ui, src: &Src) -> Laid {
    let Src { text, base, width, multiline, rtl, set: l, .. } = *src;
    let ppp = ui.pixels_per_point();
    let snap = |x: f32| (x * ppp).round() / ppp;
    let c: Vec<char> = text.chars().collect();
    // where each character starts, and which one starts at each byte
    let byte: Vec<usize> = text.char_indices().map(|x| x.0).chain([text.len()]).collect();
    let mut char_at = vec![0; text.len() + 1];
    byte.iter().enumerate().for_each(|(i, b)| char_at[*b] = i);
    let style = |i: usize| src.chars.get(i).copied();
    let fmt = |i: usize| style(i).and_then(|k| src.formats.get(k as usize)).unwrap_or(base);
    let side = l.indent + QUOTE * l.quote as f32;
    let most = (width - side).max(40.0);

    let pieces = |a: usize, b: usize| -> Vec<Piece> {
        let mut v: Vec<Piece> = vec![];
        for i in a..b {
            let pic = if c[i] == PIC { src.pictures.iter().find(|p| p.0 == i).map(|p| p.1) } else { None };
            match v.last_mut() {
                Some(l) if pic.is_none() && l.pic.is_none() && style(l.a) == style(i) => l.b = i + 1,
                // a picture that's wider than the box is shown smaller
                _ => v.push(Piece { a: i, b: i + 1, pic: pic.map(|p| p * (most / p.x.max(1.0)).min(1.0)) }),
            }
        }
        v
    };
    let piece_width = |p: &Piece| match p.pic {
        Some(s) => s.x,
        None => ui.fonts_mut(|x| x.layout_no_wrap(text[byte[p.a]..byte[p.b]].to_owned(), fmt(p.a).font_id.clone(), base.color)).size().x,
    };
    let measure = |a: usize, b: usize| -> f32 { pieces(a, b).iter().map(piece_width).sum() };

    // rows, by the order it's read in
    let mut rows: Vec<Row> = vec![];
    let (mut start, mut first) = (0, true);
    if multiline && width > 0.0 {
        let mut x = 0.0;
        let mut i = l.hang.min(c.len());
        while i < c.len() {
            // a word (a picture is one), and the spaces after it
            let mut e = i + 1;
            if c[i] == ' ' {
                e = i;
            } else if c[i] != PIC {
                while e < c.len() && c[e] != ' ' && c[e] != PIC && !(c[e - 1] == '-' && c[e].is_alphabetic()) {
                    e += 1;
                }
            }
            let s = (e..c.len()).find(|&k| c[k] != ' ').unwrap_or(c.len());
            let w = measure(i, e);
            if x > 0.0 && x + w > most + 0.5 {
                rows.push(Row { a: start, b: i, first });
                (start, first, x) = (i, false, 0.0);
            }
            if w > most + 0.5 && c[i] != PIC {
                // too long for any row: it breaks anywhere
                let mut k = i;
                for s in text[byte[i]..byte[e]].graphemes(true) {
                    let w = sign_width(ui, &fmt(k).font_id, s);
                    if x > 0.0 && x + w > most {
                        rows.push(Row { a: start, b: k, first });
                        (start, first, x) = (k, false, 0.0);
                    }
                    x += w;
                    k += s.chars().count();
                }
            } else {
                x += w;
            }
            x += measure(e, s);
            i = s;
        }
    }
    rows.push(Row { a: start, b: c.len(), first });

    // all of it in the order it's seen in
    let order = Order::new(text, rtl);
    let mut job = LayoutJob::default();
    let mut seen: Vec<(Vec<(Piece, bool)>, f32)> = vec![];
    for (i, r) in rows.iter().enumerate() {
        let own = if c.is_empty() { src.empty } else { fmt(r.a) };
        // (a row with nothing on it is as high as this says)
        push(&mut job, if i > 0 { "\n" } else { "" }, own);
        let mut all = vec![];
        for (run, rtl) in order.runs(byte[r.a]..byte[r.b]) {
            let mut p = pieces(char_at[run.start], char_at[run.end]);
            if rtl {
                p.reverse();
            }
            all.extend(p.into_iter().map(|p| (p, rtl)));
        }
        // letters of all sizes stand on one line
        let low = all.iter().filter(|(p, _)| p.pic.is_none()).map(|(p, _)| below(ui, fmt(p.a))).fold(f32::NEG_INFINITY, f32::max);
        let low = if low.is_finite() { low } else { below(ui, own) };
        for (p, rtl) in &all {
            if let Some(size) = p.pic {
                let start = job.text.len();
                job.text.push(' ');
                let f = TextFormat { font_id: FontId::proportional(1.0), color: Color32::TRANSPARENT, line_height: Some(size.y + low), ..Default::default() };
                job.sections.push(LayoutSection { leading_space: size.x, ..LayoutSection::new(ByteIndex(start)..ByteIndex(job.text.len()), f) });
                continue;
            }
            let mut f = fmt(p.a).clone();
            if below(ui, &f) < low - 0.01 {
                let x = face(ui, &f.font_id);
                f.line_height = Some(2.0 * (low + x.ascent) - x.height);
            }
            push_run(&mut job, &text[byte[p.a]..byte[p.b]], &f, *rtl);
        }
        seen.push((all, low));
    }
    job.wrap.max_width = f32::INFINITY;
    job.keep_trailing_whitespace = true;
    let visual = ui.fonts_mut(|f| f.layout_job(job));
    if visual.rows.len() != rows.len() {
        // shouldn't happen: at least the text is there
        let mut job = LayoutJob::single_section(text.to_owned(), base.clone());
        job.wrap.max_width = if multiline { width.max(1.0) } else { f32::INFINITY };
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let extra = Extra { rows: galley.rows.iter().map(|r| Arc::new(Signs::of(r))).collect(), ..Default::default() };
        return Laid { far: galley.size().x, galley, extra };
    }

    let mut g: Galley = (*visual).clone();
    let mut extra = Extra::default();
    let mut far = width;
    for ((r, (all, low)), placed) in rows.iter().zip(&seen).zip(&mut g.rows) {
        let content = placed.row.size.x;
        // where every sign is, from where the row starts
        let mut signs: Vec<Sign> = vec![];
        let mut x = 0.0;
        for (p, back) in all {
            let w = piece_width(p);
            let parts: Vec<(usize, f32)> = match p.pic {
                Some(_) => vec![(1, w)],
                None => text[byte[p.a]..byte[p.b]].graphemes(true).map(|s| (s.chars().count(), sign_width(ui, &fmt(p.a).font_id, s))).collect(),
            };
            let sum: f32 = parts.iter().map(|p| p.1).sum();
            let k = if sum > 0.0 { w / sum } else { 1.0 };
            let (mut from, mut read) = (p.a - r.a, 0.0);
            for (n, sw) in parts {
                let sw = sw * k;
                let left = if *back { x + w - read - sw } else { x + read };
                signs.push(Sign { from, to: from + n, left, right: left + sw, rtl: *back });
                from += n;
                read += sw;
            }
            x += w;
        }
        signs.sort_by_key(|s| s.from);
        let scale = if x > 0.0 { content / x } else { 1.0 };
        for s in &mut signs {
            (s.left, s.right) = (s.left * scale, s.right * scale);
        }

        // spaces at its end don't count, nor does the bullet before it
        let end = (r.a..r.b).rev().find(|&i| c[i] != ' ').map_or(r.a, |i| i + 1);
        let spare = measure(end, r.b) * scale;
        let hang = if r.first { measure(r.a, (r.a + l.hang).min(r.b)) * scale } else { 0.0 };
        let shown = content - spare - hang;
        let (left, right) = if rtl { (0.0, width - side) } else { (side, width) };
        let mut x = match l.align {
            Some(Align::Center) => (left + right - shown) / 2.0,
            Some(Align::Max) => right - shown,
            None if rtl => right - shown,
            _ => left,
        } - if rtl { spare } else { hang };
        if !multiline {
            x = x.max(0.0);
        }
        placed.pos.x = snap(x);
        // (no newline ends a row here: see `Galley::concat`)
        placed.ends_with_newline = false;
        far = far.max(placed.pos.x + content - if multiline && !rtl { spare } else { 0.0 });
        let height = placed.row.size.y;
        let line_y = placed.pos.y + height - low;
        for (p, _) in all {
            if let Some(size) = p.pic {
                let left = signs.iter().find(|s| s.from == p.a - r.a).map_or(0.0, |s| s.left);
                extra.pictures.push((p.a, Rect::from_min_size(pos2(placed.pos.x + left, line_y - size.y), size)));
            }
        }
        for k in 0..l.quote {
            let x = 5.0 + QUOTE * k as f32;
            let x = snap(if rtl { width - 1.0 - x } else { x });
            extra.bars.push(Rect::from_min_size(pos2(x, placed.pos.y), vec2(1.0, height)));
        }
        let row = Arc::make_mut(&mut placed.row);
        // The glyph list is replaced below, so the painter can no longer tell which vertices
        // belong to color emoji (and would tint them with the text color): bake their color now.
        let colored: Vec<usize> = row
            .visuals
            .glyph_vertex_range
            .clone()
            .filter(|&v| {
                let i = row.glyphs.partition_point(|g| g.first_vertex as usize <= v);
                i.checked_sub(1).and_then(|i| row.glyphs.get(i)).is_some_and(|g| g.is_color && !g.uv_rect.is_nothing())
            })
            .collect();
        for v in colored {
            let v = &mut row.visuals.mesh.vertices[v];
            v.color = Color32::from_white_alpha(v.color.a());
        }
        if let Some(template) = row.glyphs.first().copied() {
            let vend = row.visuals.glyph_vertex_range.end as u32;
            row.glyphs = signs
                .iter()
                .flat_map(|s| (s.from..s.to).map(move |j| (j, s)))
                .map(|(j, s)| {
                    let i = r.a + j;
                    let f = face(ui, &if c[i] == PIC { base } else { fmt(i) }.font_id);
                    let mut gl = template;
                    gl.chr = c[i];
                    // (all of a sign's width is its first character's)
                    let first = j == s.from;
                    gl.pos = pos2(if first { s.start() } else { s.end() }, height - low);
                    gl.advance_width = if first { s.right - s.left } else { 0.0 };
                    (gl.font_ascent, gl.font_height, gl.line_height) = (f.ascent, f.height, f.height);
                    gl.first_vertex = vend;
                    gl.is_color = false;
                    gl
                })
                .collect();
        } else {
            row.glyphs.clear();
        }
        // where the cursor goes at the end of a row is `size.x`
        row.size.x = signs.last().map_or(0.0, Sign::end);
        for s in &mut signs {
            (s.left, s.right) = (s.left + placed.pos.x, s.right + placed.pos.x);
        }
        extra.rows.push(Arc::new(Signs { all: signs, rtl }));
    }
    Laid { galley: Arc::new(g), extra, far }
}

/// Every row's first character and how many it has.
fn row_starts(g: &Galley) -> Vec<(usize, usize)> {
    let mut base = 0;
    g.rows
        .iter()
        .map(|r| {
            let n = r.glyphs.len();
            let out = (base, n);
            base += n + usize::from(r.ends_with_newline);
            out
        })
        .collect()
}

/// Where the cursor is: (row, x), and whether the letter it stands at goes from right to left.
///
/// Where two directions meet, one place in the text is two places on screen: after "Dan" in
/// "שלום Dan שלום" is at the right of that word, and before the space that follows is at its left.
/// `prefer_next_row` says which it is: with the letter that comes after the cursor, or else with
/// the one before it.
fn caret(g: &Galley, rows: &[Arc<Signs>], at: CCursor) -> (usize, f32, bool) {
    let l = g.layout_from_cursor(at);
    let r = l.row.min(g.rows.len().saturating_sub(1));
    let k = l.column.0;
    let start = g.rows.get(r).map_or(0.0, |row| row.pos.x);
    let Some(line) = signs(g, rows, r) else { return (r, start, false) };
    let before = line.all.iter().find(|s| s.from < k && k <= s.to);
    let after = line.all.iter().find(|s| s.from <= k && k < s.to);
    match (before, after) {
        (Some(s), None) => (r, s.end(), s.rtl),
        (Some(s), Some(_)) if !at.prefer_next_row => (r, s.end(), s.rtl),
        (_, Some(s)) => (r, s.start(), s.rtl),
        (None, None) => (r, start, line.rtl),
    }
}

/// The place in row `r` nearest to `x`: beside the letter that's there.
fn nearest(g: &Galley, rows: &[Arc<Signs>], r: usize, x: f32) -> CCursor {
    let base = row_starts(g).get(r).map_or(0, |s| s.0);
    let at = |k: usize, next: bool| CCursor { index: CharIndex(base + k), prefer_next_row: next };
    let Some(line) = signs(g, rows, r) else { return at(0, true) };
    let left = line.all.iter().map(|s| s.left).fold(f32::INFINITY, f32::min);
    let right = line.all.iter().map(|s| s.right).fold(f32::NEG_INFINITY, f32::max);
    if x <= left || x >= right {
        // beside the row: where it starts, or where it ends
        if (x <= left) != line.rtl {
            return at(0, true);
        }
        let soft = r + 1 < g.rows.len() && !g.rows[r].ends_with_newline;
        // (of a row that goes on below: not after the space there, which can't be seen)
        return match line.all.last() {
            Some(s) if soft && g.rows[r].glyphs.get(s.from).is_some_and(|g| g.chr == ' ') => at(s.from, false),
            s => at(s.map_or(0, |s| s.to), false),
        };
    }
    let far = |s: &&Sign| (s.left - x).max(x - s.right).max(0.0);
    let Some(s) = line.all.iter().filter(|s| s.right > s.left).min_by(|a, b| far(a).total_cmp(&far(b))) else { return at(0, true) };
    if (x < (s.left + s.right) / 2.0) == s.rtl { at(s.to, false) } else { at(s.from, true) }
}

/// The row at this height, or the one nearest to it.
fn row_at(g: &Galley, y: f32) -> usize {
    g.rows.iter().position(|r| y < r.pos.y + r.size.y).unwrap_or(g.rows.len().saturating_sub(1))
}

/// The place in the text nearest to `p` (in the galley's coordinates).
fn cursor_at(g: &Galley, rows: &[Arc<Signs>], p: Vec2) -> CCursor {
    nearest(g, rows, row_at(g, p.y), p.x)
}

/// The character that's at `p`. Beside a row: its first or its last one that can be seen. In an empty
/// row: where that is in the text.
fn char_at(g: &Galley, rows: &[Arc<Signs>], p: Vec2) -> usize {
    let r = row_at(g, p.y);
    let base = row_starts(g).get(r).map_or(0, |s| s.0);
    let Some(line) = signs(g, rows, r) else { return base };
    let wide = || line.all.iter().filter(|s| s.right > s.left);
    if let Some(s) = wide().find(|s| s.left <= p.x && p.x < s.right) {
        return base + s.from;
    }
    let mut seen = wide().filter(|s| g.rows[r].glyphs.get(s.from).is_some_and(|g| !g.chr.is_whitespace()));
    let at_left = wide().all(|s| p.x < s.left);
    base + if at_left != line.rtl { seen.next() } else { seen.next_back() }.map_or(0, |s| s.from)
}

/// The word (`taps` 2) or the paragraph that the character `n` is in; nothing in an empty row.
fn around(text: &str, n: usize, taps: u32) -> Range<usize> {
    let total = text.chars().count();
    // (after the last letter is still with it)
    let n = if n >= total && !text.ends_with('\n') { total.saturating_sub(1) } else { n };
    let parts: Vec<&str> = if taps == 2 { text.split_word_bounds().collect() } else { text.split_inclusive('\n').collect() };
    let mut from = 0;
    for part in parts {
        let to = from + part.chars().count();
        if n < to {
            let end = to - usize::from(part.ends_with('\n'));
            return if from < end { from..end } else { n..n };
        }
        from = to;
    }
    n..n
}

/// One step to the right (or left) on screen, over one letter: in mixed text that isn't always the
/// next one.
fn sideways(g: &Galley, rows: &[Arc<Signs>], at: CCursor, right: bool, total: usize) -> CCursor {
    let (r, x, _) = caret(g, rows, at);
    let (Some(line), Some(&(base, n))) = (signs(g, rows, r), row_starts(g).get(r)) else { return at };
    let ahead = |s: &&Sign| s.right - s.left > 0.1 && if right { s.left > x - 0.05 } else { s.right < x + 0.05 };
    let near = |s: &&Sign| if right { s.left - x } else { x - s.right };
    let newline = g.rows[r].ends_with_newline;
    let next_row = CCursor { index: CharIndex((base + n + usize::from(newline)).min(total)), prefer_next_row: true };
    match line.all.iter().filter(ahead).min_by(|a, b| near(a).total_cmp(&near(b))) {
        Some(s) if right == s.rtl => CCursor { index: CharIndex(base + s.from), prefer_next_row: true },
        // (after the last space of a row that goes on below is where the next one starts)
        Some(s) if s.to == n && !newline && r + 1 < g.rows.len() => next_row,
        Some(s) => CCursor { index: CharIndex(base + s.to), prefer_next_row: false },
        // at the side of the row: on the one after it or before it, whichever comes there
        None if right != line.rtl => next_row,
        None => CCursor::new(base.saturating_sub(1)),
    }
}

/// The caret on screen (in the galley's coordinates), as high as the letters there; and whether it
/// goes to the left of its place, as in right-to-left text. (Else it'd be over the letter that was
/// typed last: a Hebrew י is hardly wider than the caret.)
fn caret_rect(ui: &egui::Ui, g: &Galley, rows: &[Arc<Signs>], at: CCursor, font: &FontId) -> (Rect, bool) {
    let (r, x, back) = caret(g, rows, at);
    let Some(row) = g.rows.get(r) else { return (Rect::from_min_size(pos2(0.0, 0.0), vec2(1.0, font.size)), false) };
    let k = g.layout_from_cursor(at).column.0;
    let near = row.glyphs.get(k.saturating_sub(1)).or(row.glyphs.get(k));
    let (top, height) = match near {
        Some(gl) => (gl.pos.y - gl.font_ascent, gl.font_height),
        None => {
            let f = face(ui, font);
            ((row.size.y - f.height) / 2.0, f.height)
        }
    };
    (Rect::from_min_size(pos2(x, row.pos.y + top), vec2(1.0, height)), back)
}

/// Backspace and Delete next to an emoji made of several characters (❤️, 👍🏽, 👨‍👩‍👧) remove all of it:
/// egui removes one character, and what's left of it is another emoji or can't be seen. Returns
/// whether something was removed.
fn delete_sign(ui: &egui::Ui, id: egui::Id, text: &mut String) -> bool {
    let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) else { return false };
    let Some(at) = st.cursor.char_range().and_then(|r| r.single()).map(|c| c.index.0) else { return false };
    let byte = text.char_indices().nth(at).map_or(text.len(), |c| c.0);
    let mut gone: Option<Range<usize>> = None;
    ui.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { return true };
            if gone.is_some() || !modifiers.is_none() {
                return true;
            }
            let sign = match key {
                // (a letter's vowel points go one by one)
                egui::Key::Backspace => text[..byte].graphemes(true).next_back().filter(|g| !g.starts_with(char::is_alphabetic)).map(|g| byte - g.len()..byte),
                egui::Key::Delete => text[byte..].graphemes(true).next().map(|g| byte..byte + g.len()),
                _ => None,
            };
            gone = sign.filter(|r| text[r.clone()].chars().nth(1).is_some());
            gone.is_none()
        });
    });
    let Some(r) = gone else { return false };
    let at = CCursor::new(text[..r.start].chars().count());
    text.replace_range(r, "");
    st.cursor.set_char_range(Some(CCursorRange::one(at)));
    st.store(ui.ctx(), id);
    true
}

/// A cursor that got inside a sign goes to its end, or to its start if that's where it came from.
fn outside(text: &str, c: CCursor, was: Option<usize>) -> CCursor {
    let mut n = 0;
    for g in text.graphemes(true) {
        let to = n + g.chars().count();
        if c.index.0 <= n {
            break;
        }
        if c.index.0 < to {
            let back = was.is_some_and(|w| c.index.0 < w);
            return CCursor { index: CharIndex(if back { n } else { to }), ..c };
        }
        n = to;
    }
    c
}

/// The presses on a text box.
#[derive(Clone)]
struct Presses {
    /// where the box is
    rect: Rect,
    /// when and where the button went down, and when it came up again
    down: (f64, egui::Pos2),
    up: f64,
    /// how often in a row (0: not on this box, or with Shift), and the word or the paragraph that was
    /// there
    taps: u32,
    took: Option<Range<usize>>,
}

impl Presses {
    /// What's known of this box.
    fn of<R>(ui: &egui::Ui, id: egui::Id, f: impl FnOnce(&mut Presses) -> R) -> R {
        let none = || Presses { rect: Rect::NOTHING, down: (f64::NEG_INFINITY, egui::Pos2::ZERO), up: f64::NEG_INFINITY, taps: 0, took: None };
        ui.data_mut(|d| f(d.get_temp_mut_or_insert_with(id.with("presses"), none)))
    }

    /// How often in a row it was pressed, for as long as the button is down. (egui counts them as
    /// well, but only says so when it's up again.)
    fn count(ui: &egui::Ui, id: egui::Id) -> u32 {
        let (pressed, released, held, at, time, shift) = ui.input(|i| {
            let p = &i.pointer;
            (p.primary_pressed(), p.primary_released(), p.primary_down(), p.interact_pos(), i.time, i.modifiers.shift)
        });
        if !pressed && !released && !held {
            return 0;
        }
        let at = at.map(|p| ui.ctx().layer_transform_from_global(ui.layer_id()).map_or(p, |t| t * p)).unwrap_or_default();
        Presses::of(ui, id, |p| {
            if pressed {
                let again = (time - p.down.0 < 0.5 || time - p.up < 0.3) && p.down.1.distance(at) < 6.0;
                p.taps = if shift || !p.rect.contains(at) { 0 } else if again { (p.taps + 1).min(3) } else { 1 };
                p.down = (time, at);
                p.took = None;
            }
            if released {
                p.up = time;
            }
            p.taps
        })
    }

    /// From the word (or the paragraph) that was pressed to the one that's under the pointer now.
    fn taken(ui: &egui::Ui, id: egui::Id, here: Range<usize>) -> CCursorRange {
        let first = Presses::of(ui, id, |p| p.took.get_or_insert_with(|| here.clone()).clone());
        let (primary, secondary) = if here.start < first.start {
            (CCursor { index: CharIndex(here.start), prefer_next_row: true }, CCursor::new(first.end))
        } else {
            (CCursor::new(here.end.max(first.end)), CCursor { index: CharIndex(first.start), prefer_next_row: true })
        };
        CCursorRange { primary, secondary, h_pos: None }
    }
}

enum Move {
    Side(bool),
    Rows(i32),
}

/// A text box the way it's on screen now.
pub struct Shown {
    pub response: egui::Response,
    pub galley: Arc<Galley>,
    /// where the text starts on screen
    pub pos: egui::Pos2,
    /// the pictures' characters and where they are on screen
    pub pictures: Vec<(usize, Rect)>,
    pub range: Option<CCursorRange>,
    /// where the cursor is on screen, and whether it just moved
    pub caret: Option<Rect>,
    pub moved: bool,
    rows: Vec<Arc<Signs>>,
}

impl Shown {
    /// Where the characters `sel` are on screen: from left to right, and the line they stand on.
    /// (One for each row they're in.)
    pub fn lines(&self, sel: Range<usize>) -> Vec<(egui::Rangef, f32)> {
        let mut out = vec![];
        for (r, (base, n)) in row_starts(&self.galley).into_iter().enumerate() {
            if sel.end <= base || base + n <= sel.start {
                continue;
            }
            let Some(line) = signs(&self.galley, &self.rows, r) else { continue };
            let row = &self.galley.rows[r];
            let x = line.all.iter().filter(|s| s.from + base < sel.end && sel.start < s.to + base).fold(None, |x: Option<(f32, f32)>, s| {
                let (l, r) = x.unwrap_or((s.left, s.right));
                Some((l.min(s.left), r.max(s.right)))
            });
            if let Some((left, right)) = x {
                let stand = row.glyphs.get(sel.start.saturating_sub(base)).map_or(row.size.y, |g| g.pos.y);
                out.push((egui::Rangef::new(self.pos.x + left, self.pos.x + right), self.pos.y + row.pos.y + stand));
            }
        }
        out
    }
}

/// A text box for one style of text.
pub fn text_edit(ui: &mut egui::Ui, text: &mut String, font: FontId, multiline: bool, salt: &str, cfg: impl FnOnce(egui::TextEdit) -> egui::TextEdit) -> egui::Response {
    let plain = Rc::new(Looks::default());
    let mut shown = show(ui, text, font, multiline, salt, &|_| plain.clone(), false, cfg);
    menu(ui, &mut shown, text, multiline);
    shown.response
}

/// A right click in a box: what a browser has there.
fn menu(ui: &egui::Ui, shown: &mut Shown, text: &mut String, multiline: bool) {
    let ctx = ui.ctx().clone();
    let id = shown.response.id;
    // (in a box that's in a menu itself there's no room for a second one)
    if egui::Popup::is_any_open(&ctx) && !shown.response.context_menu_opened() {
        return;
    }
    let sel = shown.range.map_or((0, 0), |r| (r.sorted_cursors()[0].index.0, r.sorted_cursors()[1].index.0));
    // what comes in place of what's selected
    let mut put: Option<String> = None;
    let mut all = false;
    shown.response.context_menu(|ui| {
        crate::theme::menu_pad(ui);
        ui.set_min_width(180.0);
        let some = sel.0 < sel.1;
        let item = |ui: &mut egui::Ui, on: bool, name: &str, keys: &str| crate::widgets::Rows::menu_keys(ui, on, name, keys);
        let picked = || text.chars().skip(sel.0).take(sel.1 - sel.0).collect::<String>();
        if item(ui, some, "Cut", "Ctrl+X") {
            ui.ctx().copy_text(picked());
            put = Some(String::new());
        }
        if item(ui, some, "Copy", "Ctrl+C") {
            ui.ctx().copy_text(picked());
        }
        if item(ui, true, "Paste", "Ctrl+V") {
            put = crate::sys::clipboard_text(ui.ctx()).map(|t| {
                let t = t.replace("\r\n", "\n").replace('\r', "\n");
                if multiline { t } else { t.trim().replace('\n', " ") }
            });
        }
        if item(ui, !text.is_empty(), "Select all", "Ctrl+A") {
            all = true;
        }
    });
    let to = match put {
        Some(new) => {
            // (Ctrl+Z goes back to how it is now)
            if let (Some(mut st), Some(r)) = (egui::TextEdit::load_state(&ctx, id), shown.range) {
                let mut undo = st.undoer();
                undo.add_undo(&(r, text.clone()));
                st.set_undoer(undo);
                st.store(&ctx, id);
            }
            let byte = |k: usize| text.char_indices().nth(k).map_or(text.len(), |c| c.0);
            text.replace_range(byte(sel.0)..byte(sel.1), &new);
            shown.response.mark_changed();
            let end = sel.0 + new.chars().count();
            (end, end)
        }
        None if all => (0, text.chars().count()),
        None => return,
    };
    crate::people::select(&ctx, id, to);
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.request_repaint();
}

/// The text box of a message: `looks` gets the text and says how it looks.
pub fn editor(ui: &mut egui::Ui, text: &mut String, font: FontId, salt: &str, looks: &dyn Fn(&str) -> Rc<Looks>, cfg: impl FnOnce(egui::TextEdit) -> egui::TextEdit) -> Shown {
    show(ui, text, font, true, salt, looks, true, cfg)
}

/// `open`: it has no frame of its own.
fn show(ui: &mut egui::Ui, text: &mut String, font: FontId, multiline: bool, salt: &str, looks: &dyn Fn(&str) -> Rc<Looks>, open: bool, cfg: impl FnOnce(egui::TextEdit) -> egui::TextEdit) -> Shown {
    let id = ui.make_persistent_id(("bidi_edit", salt));
    let focused = ui.memory(|m| m.has_focus(id));
    let deleted = focused && delete_sign(ui, id, text);
    let taps = Presses::count(ui, id);
    // then the arrows, the mouse and the selection are done here: egui takes every row to go from
    // left to right (and where a word begins or ends, a double click takes the one beside it too,
    // in any text)
    let first = looks(text);
    let own = first.needs_more(ui, text, &font) || taps > 1;
    let before = egui::TextEdit::load_state(ui.ctx(), id);
    let was = before.as_ref().and_then(|s| s.cursor.char_range());
    let mut moves: Vec<(Move, bool)> = vec![];
    if focused {
        // Ctrl+arrow goes by words, in the direction the line is read in
        let back = own && {
            let at = was.map_or(0, |r| r.primary.index.0);
            let set = &first.lines;
            let line = text.chars().take(at).filter(|c| *c == '\n').count();
            directions(text, |i| set.get(i).and_then(|l| l.rtl)).get(line).copied().unwrap_or(false)
        };
        ui.input_mut(|i| {
            i.events.retain_mut(|e| {
                use egui::Key::*;
                let egui::Event::Key { key, pressed, modifiers, .. } = e else { return true };
                let m = match key {
                    ArrowLeft | ArrowRight if own => {
                        if modifiers.ctrl || modifiers.alt || modifiers.command {
                            if back {
                                *key = if *key == ArrowLeft { ArrowRight } else { ArrowLeft };
                            }
                            return true;
                        }
                        Move::Side(*key == ArrowRight)
                    }
                    ArrowUp | ArrowDown if modifiers.ctrl || modifiers.alt => return true,
                    ArrowUp if own && multiline => Move::Rows(-1),
                    ArrowDown if own && multiline => Move::Rows(1),
                    PageUp if multiline => Move::Rows(-1000),
                    PageDown if multiline => Move::Rows(1000),
                    _ => return true,
                };
                if *pressed {
                    moves.push((m, modifiers.shift));
                }
                false
            });
        });
    }
    let stroke = ui.visuals().text_cursor.stroke;
    let fill = ui.visuals().selection.bg_fill;
    let layer = ui.layer_id();
    let shapes = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx().0);
    let mut extra = Extra::default();
    let mut out = ui
        .scope(|ui| {
            let v = ui.visuals_mut();
            crate::theme::framed(v);
            v.text_cursor.stroke.color = Color32::TRANSPARENT;
            v.text_cursor.blink = false;
            if own {
                v.selection.bg_fill = Color32::TRANSPARENT;
            }
            if open {
                v.selection.stroke.color = v.text_color();
            }
            let mut lay = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, w: f32| {
                let color = ui.visuals().text_color();
                lay(ui, buf.as_str(), &font, color, w, multiline, &looks(buf.as_str()), &mut extra)
            };
            // one-line boxes keep their text in the middle, level with the label or icon beside them
            let te = if multiline { egui::TextEdit::multiline(text) } else { egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER) };
            cfg(te.id(id).font(font.clone()).layouter(&mut lay)).show(ui)
        })
        .inner;
    let g = out.galley.clone();
    let pos = out.galley_pos;
    let mut resp = out.response.response.clone();
    Presses::of(ui, id, |p| p.rect = resp.interact_rect);
    if deleted {
        resp.mark_changed();
    }
    let mut st = out.state.clone();
    let mut range = st.cursor.char_range();
    // the same as egui does with the mouse, with the right idea of where the characters are
    let mut touched = false;
    if own && !resp.secondary_clicked() {
        if let (Some(p), Some(mut b)) = (resp.interact_pointer_pos(), before) {
            if !resp.changed() && b.cursor.pointer_interaction(ui, &resp, cursor_at(&g, &extra.rows, p - pos), &g, ui.ctx().is_being_dragged(id)) {
                st.cursor = b.cursor;
                range = if taps > 1 {
                    Some(Presses::taken(ui, id, around(text, char_at(&g, &extra.rows, p - pos), taps)))
                } else {
                    st.cursor.char_range()
                };
                touched = true;
            }
        }
    }
    // the cursor is with the letter that was just typed; where a key took it, with the next one;
    // and otherwise it stays with the one it was with (egui forgets which that is)
    if let Some(c) = range.as_mut().map(|r| &mut r.primary).filter(|_| own && !touched) {
        let same = was.map(|w| w.primary).filter(|w| w.index == c.index && !resp.changed());
        let to = same.unwrap_or(CCursor { prefer_next_row: !resp.changed(), ..*c });
        if same.is_some() || g.layout_from_cursor(to).row == g.layout_from_cursor(*c).row {
            *c = to;
        }
    }
    // a right click puts the cursor where it is (unless it's on the selection, which stays for
    // Copy and Cut): the spelling menu and Paste go by the cursor. That's when it's let go: egui
    // does so when it's pressed, whatever is selected.
    if !resp.changed() && ui.input(|i| i.pointer.secondary_down() && !i.pointer.primary_down()) {
        range = was;
    }
    if resp.secondary_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let at = cursor_at(&g, &extra.rows, p - pos);
            let on_it = was.is_some_and(|r| !r.is_empty() && (r.sorted_cursors()[0].index..=r.sorted_cursors()[1].index).contains(&at.index));
            range = if on_it { was } else { Some(CCursorRange::one(at)) };
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    if let Some(r) = range.as_mut() {
        r.primary = outside(text, r.primary, was.map(|w| w.primary.index.0));
        r.secondary = outside(text, r.secondary, was.map(|w| w.primary.index.0));
    }
    let total = text.chars().count();
    for (m, shift) in moves {
        let Some(r) = range else { break };
        let to = match m {
            Move::Side(right) if !shift && !r.is_empty() => {
                // to that side of what's selected
                let (p, s) = (caret(&g, &extra.rows, r.primary), caret(&g, &extra.rows, r.secondary));
                let ahead = if p.0 != s.0 { (p.0 > s.0) == right } else { (p.1 > s.1) == right };
                range = Some(CCursorRange::one(if ahead { r.primary } else { r.secondary }));
                continue;
            }
            Move::Side(right) => sideways(&g, &extra.rows, r.primary, right, total),
            Move::Rows(by) => {
                let (row, x, _) = caret(&g, &extra.rows, r.primary);
                let x = r.h_pos.unwrap_or(x);
                // a page is what's in view, less a row
                let page = || ((ui.clip_rect().height() / g.rows.get(row).map_or(20.0, |r| r.size.y.max(8.0))) as i32 - 1).max(1);
                let by = if by.abs() > 1 { by.signum() * page() } else { by };
                let to = row as i32 + by;
                let c = if by.abs() == 1 && to < 0 {
                    CCursor::new(0)
                } else if by.abs() == 1 && to as usize >= g.rows.len() {
                    CCursor::new(total)
                } else {
                    nearest(&g, &extra.rows, to.clamp(0, g.rows.len() as i32 - 1) as usize, x)
                };
                range = Some(CCursorRange { primary: c, secondary: if shift { r.secondary } else { c }, h_pos: Some(x) });
                continue;
            }
        };
        range = Some(if shift { CCursorRange { primary: to, secondary: r.secondary, h_pos: None } } else { CCursorRange::one(to) });
    }
    // (cursors on either side of a row's break count as the same, but aren't on screen)
    let full = |r: Option<CCursorRange>| r.map(|r| (r.primary.index, r.primary.prefer_next_row, r.secondary.index, r.h_pos.map(f32::to_bits)));
    // egui lets go of what's selected along with the focus, but a click on "Bold", a font or
    // "Copy" is about just that
    let kept = !resp.changed() && !ui.memory(|m| m.has_focus(id)) && full(range) != full(was);
    if kept {
        range = was;
    }
    let moved = !kept && full(range) != full(out.state.cursor.char_range());
    if moved || kept || touched {
        st.cursor.set_char_range(range);
    }
    // (that egui has forgotten which letter the cursor is with is nothing new)
    if moved && full(range) != full(was) {
        ui.ctx().request_repaint();
    }
    if moved || kept || touched {
        st.clone().store(ui.ctx(), id);
    }
    out.state = st;

    let painter = ui.painter_at(resp.rect.expand(1.0));
    let shift = pos.to_vec2();
    for b in &extra.bars {
        painter.rect_filled(b.translate(shift), 0.0, Color32::from_gray(if ui.visuals().dark_mode { 0x66 } else { 0xcc }));
    }
    let has_focus = ui.memory(|m| m.has_focus(id));
    if let Some(r) = range.filter(|_| has_focus || first.hold) {
        if own && !r.is_empty() {
            let [a, b] = r.sorted_cursors();
            // behind the letters, except where a color behind them would hide it
            let over = |i: usize| first.format(i).is_some_and(|f| f.background.a() > 0);
            let all: Vec<usize> = (a.index.0..b.index.0).collect();
            let mut behind = vec![];
            for run in all.chunk_by(|x, y| over(*x) == over(*y)) {
                let on_top = over(run[0]);
                let shapes = marked(&g, &extra.rows, run[0]..run[run.len() - 1] + 1).into_iter().map(|m| egui::Shape::rect_filled(m.translate(shift), 0.0, if on_top { fill.gamma_multiply(0.5) } else { fill }));
                if on_top { painter.extend(shapes) } else { behind.extend(shapes) }
            }
            ui.ctx().graphics_mut(|all| {
                let list = all.entry(layer);
                let mine = |s: &egui::epaint::ClippedShape| matches!(&s.shape, egui::Shape::Text(t) if Arc::ptr_eq(&t.galley, &g));
                let at = list.all_entries().skip(shapes).position(mine);
                if let Some(i) = at {
                    list.mutate_shape(egui::layers::ShapeIdx(shapes + i), |s| {
                        behind.push(std::mem::replace(&mut s.shape, egui::Shape::Noop));
                        s.shape = egui::Shape::Vec(behind);
                    });
                }
            });
        }
    }
    let mut caret = None;
    let jumped = full(was) != full(range) || resp.changed();
    if let Some(r) = range.filter(|_| has_focus) {
        let (c, back) = caret_rect(ui, &g, &extra.rows, r.primary, &font);
        let c = c.translate(shift);
        caret = Some(c);
        // blinking starts over when it moves, or something's typed
        let now = ui.input(|i| i.time);
        let key = (r.primary.index.0, r.primary.prefer_next_row, total);
        let mark = id.with("caret");
        let since = ui.data_mut(|d| {
            let last = d.get_temp_mut_or_insert_with(mark, || (key, now));
            if last.0 != key || resp.is_pointer_button_down_on() {
                *last = (key, now);
            }
            last.1
        });
        if jumped {
            ui.scroll_to_rect(c.expand2(vec2(0.0, 4.0)), None);
        }
        if ui.input(|i| i.focused) {
            const HALF: f64 = 0.53;
            let t = (now - since) % (2.0 * HALF);
            if t < HALF {
                let ppp = ui.pixels_per_point();
                let w = (stroke.width * ppp).round().max(1.0) / ppp;
                let left = (c.left() * ppp).round() / ppp - if back { w } else { 0.0 };
                painter.rect_filled(Rect::from_min_max(pos2(left, c.top()), pos2(left + w, c.bottom())), 0.0, stroke.color);
            }
            ui.ctx().request_repaint_after_secs((HALF - t % HALF) as f32);
        }
    }
    Shown { response: resp, galley: g, pos, pictures: extra.pictures.into_iter().map(|(i, r)| (i, r.translate(shift))).collect(), range, caret, moved: jumped, rows: extra.rows }
}

/// Where the characters `sel` are, as few rectangles as possible.
fn marked(g: &Galley, rows: &[Arc<Signs>], sel: Range<usize>) -> Vec<Rect> {
    let mut out = vec![];
    for (r, (base, n)) in row_starts(g).into_iter().enumerate() {
        if sel.end <= base || base + n < sel.start {
            continue;
        }
        let Some(line) = signs(g, rows, r) else { continue };
        let row = &g.rows[r];
        let mut spans: Vec<(f32, f32)> = line.all.iter().filter(|s| s.from + base < sel.end && sel.start < s.to + base).map(|s| (s.left, s.right)).collect();
        // a newline that's selected shows as a little at the end of its row
        if row.ends_with_newline && sel.contains(&(base + n)) {
            let (l, r) = line.all.iter().fold((row.pos.x, row.pos.x), |(l, r), s| (l.min(s.left), r.max(s.right)));
            spans.push(if line.rtl { (l - 5.0, l) } else { (r, r + 5.0) });
        }
        spans.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut all: Vec<(f32, f32)> = vec![];
        for s in spans {
            match all.last_mut() {
                Some(m) if s.0 <= m.1 + 0.5 => m.1 = m.1.max(s.1),
                _ => all.push(s),
            }
        }
        out.extend(all.into_iter().map(|(l, r)| Rect::from_min_max(pos2(l, row.pos.y), pos2(r, row.pos.y + row.size.y))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2};

    /// Lays out `text` in a box 300 wide.
    fn laid(text: &str, looks: Looks) -> (Arc<Galley>, Extra) {
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let mut out = None;
        ctx.run_ui(Default::default(), |ui| {
            let mut extra = Extra::default();
            let g = lay(ui, text, &FontId::proportional(13.0), Color32::WHITE, 300.0, true, &looks, &mut extra);
            out = Some((g, extra));
        })
        .textures_delta
        .clear();
        out.unwrap()
    }

    fn rows(g: &Galley) -> Vec<String> {
        g.rows.iter().map(|r| r.glyphs.iter().map(|g| g.chr).collect()).collect()
    }

    #[test]
    fn lines_without_letters_go_on_like_the_one_before() {
        assert_eq!(directions("שלום\n12:30\nhi\n- 5\n", |_| None), [true, true, false, false, false]);
        assert_eq!(directions("\nשלום", |_| None), [true, true]);
        assert_eq!(directions("hi\n1\nשלום", |i| (i == 0).then_some(true)), [true, true, true]);
    }

    #[test]
    fn every_character_has_its_place() {
        let text = "שלום Dan, נפגש ב-12:30\nok";
        let (g, extra) = laid(text, Looks::default());
        assert_eq!(rows(&g).join("\n"), text);
        let line = &extra.rows[0];
        assert!(line.rtl && line.all.len() == text.lines().next().unwrap().chars().count());
        let caret = |i: usize, next: bool| super::caret(&g, &extra.rows, CCursor { index: CharIndex(i), prefer_next_row: next });
        // the first letter is at the right, and so is the cursor before it
        let (r, x, _) = caret(0, true);
        assert!(r == 0 && (x - 300.0).abs() < 1.0, "{x}");
        assert!(caret(1, true).1 < x);
        // an English word in it goes the other way
        assert!(caret(6, true).1 > caret(5, true).1);
        // where the two meet, the cursor is with one letter or the other: "Dan" is between 5 and 8
        assert!(caret(5, false).1 > caret(7, true).1 && caret(5, true).1 < caret(6, true).1);
        assert_eq!((caret(5, false).2, caret(5, true).2), (true, false));
        // a click on each letter's sides
        for s in &line.all {
            let at = |x: f32| cursor_at(&g, &extra.rows, vec2(x, g.rows[0].pos.y + 5.0));
            let (l, r) = (at(s.left + 0.1), at(s.right - 0.1));
            assert_eq!((l.index.0, r.index.0), if s.rtl { (s.to, s.from) } else { (s.from, s.to) });
            // and there it's shown
            assert!((super::caret(&g, &extra.rows, l).1 - s.left).abs() < 0.01 && (super::caret(&g, &extra.rows, r).1 - s.right).abs() < 0.01);
        }
    }

    /// It's to the left or to the right of its place: never over the letter it belongs to.
    #[test]
    fn the_caret_is_beside_its_letter() {
        // with the letter before the cursor (as after typing it), and with the one after it
        let at = |text: &str, next: bool| {
            let (g, extra) = laid(text, Looks::default());
            (0..=text.chars().count()).map(|i| if caret(&g, &extra.rows, CCursor { index: CharIndex(i), prefer_next_row: next }).2 { '<' } else { '>' }).collect::<String>()
        };
        for next in [false, true] {
            assert_eq!(at("לוי", next), "<<<<");
            assert_eq!(at("abc", next), ">>>>");
            // a line with nothing on it yet goes on like the one before
            assert_eq!(at("לוי\n", next), "<<<<<");
            assert_eq!(at("ל\nab", next), "<<>>>");
        }
        // an English line with a Hebrew word in it, and the other way round
        assert_eq!((at("a לוי", false), at("a לוי", true)), (">>><<<".into(), ">><<<<".into()));
        assert_eq!((at("י ab", false), at("י ab", true)), ("<<<>>".into(), "<<>>>".into()));
    }

    #[test]
    fn long_text_goes_on_the_next_row() {
        let text = "מילה ".repeat(40);
        let (g, extra) = laid(&text, Looks::default());
        assert!(extra.rows.len() == g.rows.len() && extra.rows.iter().all(|r| r.all.iter().all(|s| s.right <= 300.5)));
        // down and up again, and past the ends
        let (r, x, _) = caret(&g, &extra.rows, CCursor::new(5));
        assert!(nearest(&g, &extra.rows, r + 1, x).index.0 > 5);
        assert!(g.rows.len() > 3);
        assert_eq!(rows(&g).concat(), text);
        // a word that's too long is cut
        let text = format!("א {}", "x".repeat(200));
        let (g, _) = laid(&text, Looks::default());
        assert!(g.rows.len() > 2, "{:?}", rows(&g));
        assert!(g.rect.width() <= 301.0);
        assert_eq!(rows(&g).concat(), text);
        // an emoji isn't
        let text = format!("א {}", "👍🏽".repeat(60));
        let (g, _) = laid(&text, Looks::default());
        assert!(g.rows.len() > 2 && rows(&g).iter().all(|r| !r.starts_with('🏽')), "{:?}", rows(&g));
    }

    /// Where English words of a Hebrew paragraph go on in the next row, the comma after them is still
    /// with them.
    #[test]
    fn rows_know_their_paragraph() {
        let text = format!("אמר {}hello, world, bye", "מילה ".repeat(8));
        let (g, extra) = laid(&text, Looks::default());
        let end = text.chars().count();
        let (r, x, _) = caret(&g, &extra.rows, CCursor::new(end));
        let first = row_starts(&g)[r].0;
        assert!(r > 0 && first < end, "{:?}", rows(&g));
        let row: String = text.chars().skip(first).collect();
        // the row's own letters go from left to right, whatever is between them
        let all = &extra.rows[r].all;
        assert!(all.iter().filter(|s| !s.rtl).count() > 2 && all.windows(2).filter(|w| !w[0].rtl && !w[1].rtl).all(|w| w[0].right <= w[1].left + 0.1), "{row}: {all:?}");
        assert!((x - all.iter().map(|s| s.right).fold(0.0, f32::max)).abs() < 0.5, "{row}");
    }

    /// Letters of several sizes: each one's place is where it's drawn.
    #[test]
    fn mixed_formats() {
        let f = |size: f32| TextFormat::simple(FontId::proportional(size), Color32::WHITE);
        let text = "אבג Dan דה";
        let chars: Vec<u16> = (0..text.chars().count()).map(|i| u16::from(i % 5 > 2)).collect();
        let looks = || Looks { formats: vec![f(13.0), f(26.0)], chars: chars.clone(), base: Some(f(13.0)), ..Default::default() };
        let (g, extra) = laid(text, looks());
        let line = &extra.rows[0].all;
        assert_eq!(line.len(), chars.len());
        let mut sorted: Vec<(f32, f32)> = line.iter().map(|s| (s.left, s.right)).collect();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(sorted.windows(2).all(|w| (w[0].1 - w[1].0).abs() < 0.1), "side by side: {sorted:?}");
        assert!((sorted[0].0 - g.rows[0].pos.x).abs() < 0.1 && (sorted.last().unwrap().1 - 300.0).abs() < 1.0);
        // the big ones are wider
        let w = |i: usize| line[i].right - line[i].left;
        assert!(w(8) > w(7) * 0.9 && w(4) > 8.0 && line[4].from == 4, "{line:?}");
    }

    #[test]
    fn lists_quotes_and_alignment() {
        let l = Line { indent: 55.0, hang: 4, ..Default::default() };
        let (g, extra) = laid("  • a long item that goes on for more than a single row of the box", Looks { lines: vec![l], ..Default::default() });
        assert!(g.rows.len() == 2);
        // its text starts at the indent on both rows, the bullet is before that
        assert!((caret(&g, &extra.rows, CCursor::new(4)).1 - 55.0).abs() < 1.0);
        assert!((g.rows[1].pos.x - 55.0).abs() < 1.0);
        let (g, extra) = laid("mid\nright\nquote\nולמה", Looks { lines: vec![Line { align: Some(Align::Center), ..Default::default() }, Line { align: Some(Align::Max), ..Default::default() }, Line { quote: 1, ..Default::default() }, Line { quote: 2, ..Default::default() }], ..Default::default() });
        let w = |r: usize| g.rows[r].size.x;
        assert!((g.rows[0].pos.x - (300.0 - w(0)) / 2.0).abs() < 1.0 && (g.rows[1].pos.x - (300.0 - w(1))).abs() < 1.0);
        assert!((g.rows[2].pos.x - QUOTE).abs() < 1.0);
        // one for each quote; next to Hebrew they're on the right
        assert_eq!(extra.bars.iter().map(|b| b.left().round()).collect::<Vec<_>>(), [5.0, 294.0, 281.0]);
        let at = caret(&g, &extra.rows, CCursor::new(16));
        assert!((at.1 - (300.0 - 2.0 * QUOTE)).abs() < 1.0, "{at:?}");
    }

    #[test]
    fn pictures_take_their_room() {
        let (g, extra) = laid("a\u{fffc}b", Looks { pictures: vec![(1, vec2(100.0, 60.0))], ..Default::default() });
        let (i, r) = extra.pictures[0];
        assert_eq!(i, 1);
        assert!((r.width() - 100.0).abs() < 0.1 && g.rows[0].size.y >= 60.0);
        assert!((caret(&g, &extra.rows, CCursor::new(2)).1 - caret(&g, &extra.rows, CCursor::new(1)).1 - 100.0).abs() < 1.5);
        // too wide: smaller
        let (_, extra) = laid("\u{fffc}", Looks { pictures: vec![(0, vec2(600.0, 200.0))], ..Default::default() });
        assert_eq!(extra.pictures[0].1.size(), vec2(300.0, 100.0));
    }

    #[test]
    fn empty_lines_are_as_high_as_what_was_typed_there() {
        let f = |size: f32| TextFormat { line_height: Some(size * 1.5), ..TextFormat::simple(FontId::proportional(size), Color32::WHITE) };
        // two big lines, with nothing on the second one, and a small one
        let (g, _) = laid("A\n\nb", Looks { formats: vec![f(12.0), f(32.0)], chars: vec![1, 1, 1, 0], own: true, ..Default::default() });
        assert_eq!(g.rows.iter().map(|r| r.row.size.y).collect::<Vec<_>>(), [48.0, 48.0, 18.0]);
        // and at the end, where there's no newline to go by
        let (g, _) = laid("A\n", Looks { formats: vec![f(12.0), f(32.0)], chars: vec![1, 1], own: true, ..Default::default() });
        assert_eq!(g.rows.iter().map(|r| r.row.size.y).collect::<Vec<_>>(), [48.0, 48.0]);
    }

    #[test]
    fn sizes_stand_on_one_line() {
        let f = |size: f32| TextFormat { line_height: Some(size * 1.5), ..TextFormat::simple(FontId::proportional(size), Color32::WHITE) };
        let (g, _) = laid("aB", Looks { formats: vec![f(13.0), f(32.0)], chars: vec![0, 1], base: Some(f(13.0)), ..Default::default() });
        assert!((g.rows[0].size.y - 48.0).abs() < 1.0, "{}", g.rows[0].size.y);
        assert_eq!(g.rows[0].glyphs[0].pos.y, g.rows[0].glyphs[1].pos.y);
    }

    fn context() -> Context {
        let ctx = Context::default();
        crate::theme::setup_fonts(&ctx);
        ctx
    }

    /// A text box 300 wide, and what's done in it.
    struct Typing {
        ctx: Context,
        text: String,
        multiline: bool,
        time: f64,
        rect: Rect,
        id: egui::Id,
        caret: Option<Rect>,
        marks: Vec<Rect>,
        wake: f64,
    }

    impl Typing {
        fn new(text: &str, multiline: bool) -> Typing {
            let mut t = Typing { ctx: context(), text: text.into(), multiline, time: 0.0, rect: Rect::NOTHING, id: egui::Id::NULL, caret: None, marks: vec![], wake: 0.0 };
            t.frame(vec![]);
            t.ctx.memory_mut(|m| m.request_focus(t.id));
            t.frame(vec![]);
            t
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.02;
            let input = egui::RawInput { time: Some(self.time), events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))), ..Default::default() };
            let (text, multiline) = (&mut self.text, self.multiline);
            let mut looks = None;
            let mut seen = None;
            let mut out = self.ctx.run_ui(input, |ui| {
                let r = text_edit(ui, text, crate::theme::font(15.0), multiline, "box", |t| t.frame(egui::Frame::NONE).margin(egui::Margin::ZERO).desired_width(300.0));
                seen = Some((r.rect, r.id));
                looks = Some((ui.visuals().text_cursor.stroke.color, ui.visuals().selection.bg_fill));
            });
            out.textures_delta.clear();
            (self.rect, self.id) = seen.unwrap();
            let (line, fill) = looks.unwrap();
            fn flat(s: &egui::Shape, all: &mut Vec<(Rect, Color32)>) {
                match s {
                    egui::Shape::Vec(v) => v.iter().for_each(|s| flat(s, all)),
                    egui::Shape::Rect(r) => all.push((r.rect, r.fill)),
                    _ => {}
                }
            }
            let mut all = vec![];
            out.shapes.iter().for_each(|s| flat(&s.shape, &mut all));
            self.caret = all.iter().find(|r| r.1 == line && r.0.width() < 4.0).map(|r| r.0);
            self.marks = all.iter().filter(|r| r.1 == fill).map(|r| r.0).collect();
            self.wake = out.viewport_output.values().map(|v| v.repaint_delay.as_secs_f64()).fold(f64::INFINITY, f64::min);
        }

        fn keys(&mut self, key: Key, modifiers: Modifiers, times: usize) {
            for _ in 0..times {
                self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
            }
        }

        fn write(&mut self, s: &str) {
            for c in s.chars() {
                self.frame(vec![Event::Text(c.to_string())]);
            }
        }

        fn mouse(&mut self, at: Pos2, pressed: bool, modifiers: Modifiers) {
            self.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }]);
        }

        fn click(&mut self, at: Pos2) {
            self.time += 5.0;
            self.mouse(at, true, Modifiers::NONE);
            self.mouse(at, false, Modifiers::NONE);
        }

        fn range(&self) -> CCursorRange {
            egui::TextEdit::load_state(&self.ctx, self.id).unwrap().cursor.char_range().unwrap()
        }

        fn at(&self) -> usize {
            self.range().primary.index.0
        }

        fn selected(&self) -> String {
            self.range().slice_str(&self.text).to_string()
        }

        /// Where the text is now.
        fn laid(&self) -> (Arc<Galley>, Vec<Arc<Signs>>) {
            // (somewhere else: a box that isn't shown for a frame loses the focus)
            let mut got = None;
            let mut out = context().run_ui(Default::default(), |ui| {
                let mut extra = Extra::default();
                let g = lay(ui, &self.text, &crate::theme::font(15.0), Color32::WHITE, 300.0, self.multiline, &Looks::default(), &mut extra);
                got = Some((g, extra.rows));
            });
            out.textures_delta.clear();
            got.unwrap()
        }

        /// The left and right edge on screen of the first `what` in the text.
        fn edges(&self, what: &str) -> (f32, f32) {
            let from = self.text[..self.text.find(what).unwrap()].chars().count();
            let (g, lines) = self.laid();
            let all = marked(&g, &lines, from..from + what.chars().count());
            assert_eq!(all.len(), 1, "{what}");
            (all[0].left() + self.rect.left(), all[0].right() + self.rect.left())
        }

        /// Whether the caret is right beside this place, on its right or on its left.
        fn beside(&self, x: f32, right: bool) -> bool {
            let c = self.caret.expect("a caret");
            (if right { c.left() } else { c.right() } - x).abs() < 1.1
        }
    }

    #[test]
    fn the_cursor_is_beside_what_was_typed() {
        let mut t = Typing::new("", false);
        t.write("לוי");
        assert_eq!(t.text, "לוי");
        // at the right side of the box, and the caret at the left of the last letter, not on it
        assert!((t.edges("לוי").1 - t.rect.right()).abs() < 1.0);
        assert!(t.beside(t.edges("י").0, false), "{:?}", t.caret);
        t.write(" Dan");
        assert!(t.beside(t.edges("n").1, true), "after an English word it's at its right");
        t.write(" ");
        assert!(t.beside(t.edges("Dan ").0, false), "and after a space the Hebrew goes on at its left");
        t.write("כן");
        assert!(t.beside(t.edges("ן").0, false));
        assert_eq!(t.text, "לוי Dan כן");
        // the same in an English line
        let mut t = Typing::new("", false);
        t.write("Hi דן");
        assert!((t.edges("Hi").0 - t.rect.left()).abs() < 1.0);
        assert!(t.beside(t.edges("ן").0, false));
        t.write("!");
        assert!(t.beside(t.edges("!").1, true));
    }

    #[test]
    fn arrows_go_where_they_point() {
        for text in ["אב cd הו", "ab גד ef", "שלום (Dan) 12:30, טוב? 🎉 כן", "א👍🏽ב ❤️ c", "אב"] {
            let mut t = Typing::new(text, false);
            t.keys(Key::Home, Modifiers::NONE, 1);
            let start = t.caret.unwrap().center().x;
            let away = if crate::bidi::starts_rtl(text) { (Key::ArrowLeft, Key::ArrowRight) } else { (Key::ArrowRight, Key::ArrowLeft) };
            let signs = text.graphemes(true).count();
            // over one letter at a time, to the other side …
            let mut seen = vec![start];
            for _ in 0..signs {
                t.keys(away.0, Modifiers::NONE, 1);
                seen.push(t.caret.unwrap().center().x);
            }
            let one_way = |v: &[f32]| v.windows(2).all(|w| if away.0 == Key::ArrowRight { w[1] > w[0] + 0.9 } else { w[1] < w[0] - 0.9 });
            assert!(one_way(&seen), "{text}: {seen:?}");
            let (l, r) = if away.0 == Key::ArrowRight { (start, seen[signs]) } else { (seen[signs], start) };
            let wide = t.edges(text);
            assert!((l - wide.0).abs() < 2.5 && (r - wide.1).abs() < 2.5, "{text}: from side to side, {l} {r} {wide:?}");
            // … and back
            let mut back = vec![seen[signs]];
            for _ in 0..signs {
                t.keys(away.1, Modifiers::NONE, 1);
                back.push(t.caret.unwrap().center().x);
            }
            back.reverse();
            assert!(one_way(&back), "{text}: {back:?}");
            // never into an emoji
            let edges: Vec<usize> = text.graphemes(true).scan(0, |n, g| { *n += g.chars().count(); Some(*n) }).collect();
            assert!(t.at() == 0 || edges.contains(&t.at()), "{text}: {}", t.at());
        }
    }

    #[test]
    fn an_english_word_in_a_hebrew_line_can_be_changed() {
        let mut t = Typing::new("שלום Dan עולם", true);
        // the keyboard: from the end of the line over עולם, and over Dan
        t.keys(Key::End, Modifiers::NONE, 1);
        t.keys(Key::ArrowRight, Modifiers::NONE, 5 + 3);
        assert!(t.beside(t.edges("n").1, true) && t.at() == 8, "{}", t.at());
        t.write("ny");
        assert_eq!(t.text, "שלום Danny עולם");
        assert!(t.beside(t.edges("Danny").1, true), "it's still at the right of the word");
        // the mouse: a click at each side of the word
        let y = t.rect.center().y;
        t.click(pos2(t.edges("y").1 - 1.0, y));
        assert_eq!(t.at(), 10);
        t.write("s");
        assert_eq!(t.text, "שלום Dannys עולם");
        t.click(pos2(t.edges("D").0 + 1.0, y));
        assert_eq!(t.at(), 5);
        t.write(">");
        assert_eq!(t.text, "שלום >Dannys עולם");
        // beside the text: its start and its end
        t.click(pos2(t.rect.left() + 2.0, y));
        assert_eq!(t.at(), t.text.chars().count());
        // on each letter's sides
        let (g, lines) = t.laid();
        for s in &lines[0].all {
            let (l, r) = (nearest(&g, &lines, 0, s.left + 0.1), nearest(&g, &lines, 0, s.right - 0.1));
            let want = if s.rtl { (s.to, s.from) } else { (s.from, s.to) };
            assert_eq!((l.index.0, r.index.0), want);
            // and there it's shown
            assert!((caret(&g, &lines, l).1 - s.left).abs() < 0.01 && (caret(&g, &lines, r).1 - s.right).abs() < 0.01);
        }
    }

    #[test]
    fn selecting() {
        let mut t = Typing::new("שלום Dan עולם", true);
        t.keys(Key::Home, Modifiers::NONE, 1);
        t.keys(Key::ArrowLeft, Modifiers::SHIFT, 4);
        assert_eq!(t.selected(), "שלום");
        assert_eq!(t.marks.len(), 1);
        let word = t.edges("שלום");
        assert!((t.marks[0].left() - word.0).abs() < 1.1 && (t.marks[0].right() - word.1).abs() < 1.1);
        // letting go of it: to the side the key points at
        t.keys(Key::ArrowLeft, Modifiers::NONE, 1);
        assert!(t.range().is_empty() && t.at() == 4 && t.marks.is_empty());
        // a double click takes a word, a triple click the line
        let y = t.rect.center().y;
        let (l, r) = t.edges("Dan");
        let mid = pos2((l + r) / 2.0, y);
        t.click(mid);
        t.time -= 5.0;
        t.click(mid);
        assert_eq!(t.selected().trim(), "Dan");
        t.time -= 5.0;
        t.click(mid);
        assert_eq!(t.selected(), t.text);
        // dragging from one side of the box to the other takes all of it
        t.time += 5.0;
        t.mouse(pos2(t.rect.right() - 1.0, y), true, Modifiers::NONE);
        for k in 1..=4 {
            t.frame(vec![Event::PointerMoved(pos2(t.rect.right() - 1.0 - k as f32 * 74.0, y))]);
        }
        t.mouse(pos2(t.rect.left() + 1.0, y), false, Modifiers::NONE);
        assert_eq!(t.selected(), t.text);
        // Ctrl+arrow goes by words, the way it points
        t.keys(Key::Home, Modifiers::NONE, 1);
        t.keys(Key::ArrowLeft, Modifiers::CTRL | Modifiers::COMMAND, 1);
        assert!(t.at() == 4 || t.at() == 5, "{}", t.at());
        // typing replaces it
        t.keys(Key::A, Modifiers::CTRL | Modifiers::COMMAND, 1);
        t.write("כ");
        assert_eq!(t.text, "כ");
    }

    /// A double click takes the word that's under the pointer, on any part of it, and that one only.
    #[test]
    fn a_double_click_takes_one_word() {
        for (text, words) in [
            ("שלום Dan עולם", &["שלום", "Dan", "עולם"][..]),
            ("hello big world", &["hello", "big", "world"]),
            ("a b ג ד", &["a", "b", "ג", "ד"]),
            ("ראו (12.5) Danny's 👍🏽", &["ראו", "12.5", "Danny's", "👍🏽"]),
            ("one,two", &["one", ",", "two"]),
        ] {
            for multiline in [false, true] {
                let mut t = Typing::new(text, multiline);
                let y = t.rect.center().y;
                for w in words {
                    let (l, r) = t.edges(w);
                    for x in [l + 0.4, (l + r) / 2.0, r - 0.4] {
                        let at = pos2(x, y);
                        t.click(at);
                        assert!(t.range().is_empty(), "one click only puts the cursor there");
                        // the same while the button is down and after it
                        t.mouse(at, true, Modifiers::NONE);
                        assert_eq!(t.selected(), *w, "{text}: {x} of {l}..{r}, pressed");
                        t.frame(vec![]);
                        assert_eq!(t.selected(), *w, "{text}: held");
                        t.mouse(at, false, Modifiers::NONE);
                        assert_eq!(t.selected(), *w, "{text}: let go of");
                        t.frame(vec![]);
                        assert_eq!(t.selected(), *w, "{text}: afterwards");
                        // the third takes the line, and so does another one
                        for _ in 0..2 {
                            t.mouse(at, true, Modifiers::NONE);
                            assert_eq!(t.selected(), text);
                            t.mouse(at, false, Modifiers::NONE);
                            assert_eq!(t.selected(), text);
                        }
                    }
                }
                // beside the text: its last word
                let far = if crate::bidi::starts_rtl(text) { t.rect.left() + 1.0 } else { t.rect.right() - 1.0 };
                t.click(pos2(far, y));
                t.time -= 5.0;
                t.click(pos2(far, y));
                assert_eq!(t.selected(), *words.last().unwrap());
                // somewhere else: a click of its own
                t.click(pos2(t.edges(words[0]).0 + 0.4, y));
                t.time -= 5.0;
                t.click(pos2(t.edges(words[1]).0 + 0.4, y));
                assert!(t.range().is_empty());
                // much later: too
                t.click(pos2(t.edges(words[1]).0 + 0.4, y));
                assert!(t.range().is_empty());
            }
        }
        // typing goes on at the right place, and an empty box or row has no words
        let mut t = Typing::new("hello big world", false);
        let at = pos2(t.edges("big").0 + 0.4, t.rect.center().y);
        t.click(at);
        t.time -= 5.0;
        t.click(at);
        t.write("small");
        assert_eq!(t.text, "hello small world");
        for text in ["", "ab\n", "\nab", "אב\n"] {
            let mut t = Typing::new(text, true);
            let (g, _) = t.laid();
            let r = g.rows.iter().position(|r| r.glyphs.is_empty()).unwrap();
            let at = pos2(t.rect.center().x, t.rect.top() + g.rows[r].rect().center().y);
            for _ in 0..3 {
                t.click(at);
                t.time -= 5.0;
                assert!(t.range().is_empty(), "{text:?}: {:?}", t.selected());
            }
        }
    }

    /// Dragging on from a double click takes whole words, to both sides.
    #[test]
    fn dragging_on_takes_whole_words() {
        for (text, words) in [("שלום Dan עולם טוב", ["שלום", "Dan", "עולם", "טוב"]), ("hello big old world", ["hello", "big", "old", "world"])] {
            let mut t = Typing::new(text, false);
            let y = t.rect.center().y;
            let mid = |t: &Typing, w: &str| { let (l, r) = t.edges(w); pos2((l + r) / 2.0, y) };
            let (a, b, c, d) = (mid(&t, words[0]), mid(&t, words[1]), mid(&t, words[2]), mid(&t, words[3]));
            t.click(b);
            t.mouse(b, true, Modifiers::NONE);
            assert_eq!(t.selected(), words[1]);
            // (in steps: egui only drags once it has moved enough)
            let go = |t: &mut Typing, from: Pos2, to: Pos2| (1..=4).for_each(|k| t.frame(vec![Event::PointerMoved(from + (to - from) * (k as f32 / 4.0))]));
            go(&mut t, b, d);
            assert_eq!(t.selected(), words[1..].join(" "));
            assert_eq!(t.at(), text.chars().count(), "the cursor is at the side the pointer is on");
            go(&mut t, d, c);
            assert_eq!(t.selected(), words[1..3].join(" "));
            go(&mut t, c, a);
            assert_eq!(t.selected(), words[..2].join(" "));
            assert_eq!(t.at(), 0);
            t.mouse(a, false, Modifiers::NONE);
            assert_eq!(t.selected(), words[..2].join(" "));
            t.frame(vec![]);
            assert_eq!(t.selected(), words[..2].join(" "));
            // an ordinary drag still goes by letters
            t.time += 5.0;
            let from = pos2(t.edges(words[0]).0 + 0.4, y);
            let to = pos2(t.edges(words[0]).1 - 0.4, y);
            t.mouse(from, true, Modifiers::NONE);
            go(&mut t, from, to);
            t.mouse(to, false, Modifiers::NONE);
            assert_eq!(t.selected(), words[0]);
            // and Shift with a click goes from where the cursor is
            t.click(pos2(t.edges(words[1]).0 + 0.4, y));
            t.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
            t.click(pos2(t.edges(words[1]).1 - 0.4, y));
            assert_eq!(t.selected(), words[1]);
        }
    }

    #[test]
    fn up_and_down() {
        let text = "מילה ועוד מילה ".repeat(12) + "\nEnglish\n\nסוף";
        let mut t = Typing::new(&text, true);
        let (g, lines) = t.laid();
        assert!(g.rows.len() > 5 && lines.len() == g.rows.len());
        assert_eq!(g.rows.iter().map(|r| r.glyphs.iter().map(|g| g.chr).collect::<String>() + if r.ends_with_newline { "\n" } else { "" }).collect::<String>(), text);
        assert!(lines.iter().flat_map(|l| &l.all).all(|s| s.right <= 300.5));
        // up and down keep to their place
        t.keys(Key::Home, Modifiers::CTRL | Modifiers::COMMAND, 1);
        t.keys(Key::ArrowLeft, Modifiers::NONE, 3);
        let x = t.caret.unwrap().center().x;
        for _ in 0..3 {
            let y = t.caret.unwrap().center().y;
            t.keys(Key::ArrowDown, Modifiers::NONE, 1);
            let c = t.caret.unwrap().center();
            assert!((c.x - x).abs() < 9.0 && c.y > y + 5.0, "{c:?} {x} {y}");
        }
        t.keys(Key::ArrowUp, Modifiers::NONE, 3);
        assert_eq!(t.at(), 3);
        // over the end of a row to the next one, and back
        let first: usize = g.rows[0].glyphs.len();
        t.keys(Key::ArrowLeft, Modifiers::NONE, first - 3);
        assert!(t.at() == first && (t.caret.unwrap().right() - t.rect.right()).abs() < 2.5, "{} {:?}", t.at(), t.caret);
        t.keys(Key::ArrowRight, Modifiers::NONE, 1);
        assert_eq!(t.at(), first - 1);
        // to the very end
        t.keys(Key::ArrowDown, Modifiers::NONE, g.rows.len());
        assert_eq!(t.at(), text.chars().count());
        // a selection over several rows marks all of them
        t.keys(Key::A, Modifiers::CTRL | Modifiers::COMMAND, 1);
        assert_eq!(t.marks.len(), g.rows.len(), "{:?}", t.marks);
        assert!(t.marks[1].width() > 200.0);
        // a word that's too long is cut
        let t = Typing::new(&format!("א {}", "x".repeat(200)), true);
        let (g, _) = t.laid();
        assert!(g.rows.len() > 3 && g.rect.width() <= 301.0);
    }

    #[test]
    fn emoji_are_one_sign() {
        let mut t = Typing::new("היי 👍🏽❤️", false);
        t.keys(Key::End, Modifiers::NONE, 1);
        t.keys(Key::Backspace, Modifiers::NONE, 1);
        assert_eq!(t.text, "היי 👍🏽");
        t.keys(Key::Backspace, Modifiers::NONE, 1);
        assert_eq!(t.text, "היי ");
        // in English text too
        let mut t = Typing::new("a👨‍👩‍👧b", false);
        t.keys(Key::Home, Modifiers::NONE, 1);
        t.keys(Key::ArrowRight, Modifiers::NONE, 2);
        assert_eq!(t.at(), 6);
        t.keys(Key::ArrowLeft, Modifiers::NONE, 1);
        assert_eq!(t.at(), 1);
        t.keys(Key::Delete, Modifiers::NONE, 1);
        assert_eq!(t.text, "ab");
        // vowel points go one by one
        let mut t = Typing::new("שָׁ", false);
        t.keys(Key::End, Modifiers::NONE, 1);
        t.keys(Key::Backspace, Modifiers::NONE, 1);
        assert_eq!(t.text.chars().count(), 2);
    }

    /// A box that only blinks doesn't keep the app busy.
    #[test]
    fn nothing_to_do() {
        for text in ["שלום Dan", "Dan"] {
            let mut t = Typing::new(text, false);
            t.keys(Key::ArrowLeft, Modifiers::NONE, 2);
            (0..5).for_each(|_| t.frame(vec![]));
            assert!(t.wake > 0.1, "{text}: {}", t.wake);
        }
    }
}
