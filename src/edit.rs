//! Text boxes that get Hebrew and mixed text right and, for the message being written, fonts of
//! several sizes, lists, alignment, quotes and pictures.
//!
//! egui's text box finds its cursor through `galley.rows[..].glyphs[i]` = the i-th *logical*
//! character, and takes it that those go from left to right. So here the text is laid out in the
//! order it's seen in (the right picture), and then every row's glyph list is replaced with one
//! glyph per logical character whose x is where the cursor goes *before* that character: its left
//! edge, or its right edge in right-to-left text. Plain left-to-right text is left to egui.

use crate::bidi::{has_rtl, is_rtl_char, line_runs, push, push_run, starts_rtl};
use egui::epaint::text::{ByteIndex, CharIndex, LayoutSection};
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Align, Color32, FontFamily, FontId, Galley, Rect, TextFormat, Vec2, pos2, vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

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
    fonts: HashMap<(u32, FontFamily), (Face, HashMap<char, f32>)>,
}

thread_local! {
    /// What was measured already: a long text asks for every letter in every frame.
    static SIZES: RefCell<Sizes> = RefCell::default();
}

fn with_font<R>(ui: &egui::Ui, font: &FontId, f: impl FnOnce(&Face, &mut HashMap<char, f32>) -> R) -> R {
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

fn char_width(ui: &egui::Ui, font: &FontId, c: char) -> f32 {
    with_font(ui, font, |_, w| *w.entry(c).or_insert_with(|| ui.fonts_mut(|x| x.layout_no_wrap(c.to_string(), font.clone(), Color32::WHITE)).size().x))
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
            last = set(i).unwrap_or_else(|| if l.chars().any(|c| is_rtl_char(c) || c.is_alphabetic()) { starts_rtl(l) } else { last });
            last
        })
        .collect()
}

/// Room for the line next to a quote, like Gmail's 0.8ex + 1px + 1ex.
const QUOTE: f32 = 13.0;

/// What's on a laid out text besides the letters, in the galley's coordinates.
#[derive(Default)]
struct Extra {
    /// per row, each character's (left, width) from where the row starts
    boxes: Vec<Arc<[(f32, f32)]>>,
    /// ... and whether it goes from right to left
    rtl: Vec<bool>,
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
        extra.boxes.extend(l.extra.boxes.iter().cloned());
        extra.rtl.extend(&l.extra.rtl);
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
                for k in i..e {
                    let w = char_width(ui, &fmt(k).font_id, c[k]);
                    if x > 0.0 && x + w > most {
                        rows.push(Row { a: start, b: k, first });
                        (start, first, x) = (k, false, 0.0);
                    }
                    x += w;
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
    let mut job = LayoutJob::default();
    let mut seen: Vec<(Vec<(Piece, bool)>, f32)> = vec![];
    for (i, r) in rows.iter().enumerate() {
        let own = if c.is_empty() { src.empty } else { fmt(r.a) };
        // (a row with nothing on it is as high as this says)
        push(&mut job, if i > 0 { "\n" } else { "" }, own);
        let mut all = vec![];
        for (run, rtl) in line_runs(&text[byte[r.a]..byte[r.b]], rtl) {
            let mut p = pieces(char_at[byte[r.a] + run.start], char_at[byte[r.a] + run.end]);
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
        let extra = Extra { boxes: vec![Arc::from([]); galley.rows.len()], rtl: vec![false; galley.rows.len()], ..Default::default() };
        return Laid { far: galley.size().x, galley, extra };
    }

    let mut g: Galley = (*visual).clone();
    let mut extra = Extra::default();
    let mut far = width;
    for ((r, (all, low)), placed) in rows.iter().zip(&seen).zip(&mut g.rows) {
        let content = placed.row.size.x;
        // where each character is: (left, width, right to left)
        let mut geo = vec![(0.0f32, 0.0f32, false); r.b - r.a];
        let mut x = 0.0;
        for (p, rtl) in all {
            let w = piece_width(p);
            if p.pic.is_some() {
                geo[p.a - r.a] = (x, w, *rtl);
                x += w;
                continue;
            }
            let ws: Vec<f32> = (p.a..p.b).map(|i| char_width(ui, &fmt(i).font_id, c[i])).collect();
            let sum: f32 = ws.iter().sum();
            let k = if sum > 0.0 { w / sum } else { 1.0 };
            let mut acc = 0.0;
            for (j, cw) in ws.iter().enumerate() {
                let cw = cw * k;
                geo[p.a - r.a + j] = (if *rtl { x + w - acc - cw } else { x + acc }, cw, *rtl);
                acc += cw;
            }
            x += w;
        }
        let scale = if x > 0.0 { content / x } else { 1.0 };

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
                let at = pos2(placed.pos.x + geo[p.a - r.a].0 * scale, line_y - size.y);
                extra.pictures.push((p.a, Rect::from_min_size(at, size)));
            }
        }
        for k in 0..l.quote {
            let x = 5.0 + QUOTE * k as f32;
            let x = snap(if rtl { width - 1.0 - x } else { x });
            extra.bars.push(Rect::from_min_size(pos2(x, placed.pos.y), vec2(1.0, height)));
        }
        extra.boxes.push(geo.iter().map(|&(l, w, _)| (l * scale, w * scale)).collect());
        extra.rtl.push(rtl);
        let row = Arc::make_mut(&mut placed.row);
        if let Some(template) = row.glyphs.first().copied() {
            let vend = row.visuals.glyph_vertex_range.end as u32;
            row.glyphs = geo
                .iter()
                .enumerate()
                .map(|(j, &(l, w, back))| {
                    let i = r.a + j;
                    let f = face(ui, &if c[i] == PIC { base } else { fmt(i) }.font_id);
                    let mut gl = template;
                    gl.chr = c[i];
                    gl.pos = pos2(if back { (l + w) * scale } else { l * scale }, height - low);
                    gl.advance_width = w * scale;
                    (gl.font_ascent, gl.font_height, gl.line_height) = (f.ascent, f.height, f.height);
                    gl.first_vertex = vend;
                    gl
                })
                .collect();
        } else {
            row.glyphs.clear();
        }
        // the end of a row is `size.x`: in right-to-left text that's its left edge
        if rtl {
            row.size.x = 0.0;
        }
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

/// Where the cursor goes in row `r` before its character `k`.
fn x_in(g: &Galley, r: usize, k: usize) -> f32 {
    g.rows.get(r).map_or(0.0, |row| row.pos.x + row.x_offset(CharIndex(k)))
}

/// The place in row `r` nearest to `x`.
fn nearest(g: &Galley, r: usize, x: f32) -> CCursor {
    let (base, n) = row_starts(g).get(r).copied().unwrap_or_default();
    let far = |k: usize| (x_in(g, r, k) - x).abs();
    let k = (0..=n).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0);
    CCursor { index: CharIndex(base + k), prefer_next_row: k == 0 }
}

/// The place in the text nearest to `p` (in the galley's coordinates).
fn cursor_at(g: &Galley, p: Vec2) -> CCursor {
    let r = g.rows.iter().position(|r| p.y < r.pos.y + r.size.y).unwrap_or(g.rows.len().saturating_sub(1));
    nearest(g, r, p.x)
}

/// Where the cursor is: (row, x).
fn caret(g: &Galley, at: CCursor) -> (usize, f32) {
    let l = g.layout_from_cursor(at);
    let r = l.row.min(g.rows.len().saturating_sub(1));
    (r, x_in(g, r, l.column.0))
}

/// One step to the right (or left) on screen: in mixed text that isn't always the next character.
fn sideways(g: &Galley, at: CCursor, right: bool, total: usize) -> CCursor {
    let (r, x) = caret(g, at);
    let Some(&(base, n)) = row_starts(g).get(r) else { return at };
    let mut best: Option<(f32, usize)> = None;
    for k in 0..=n {
        let d = if right { x_in(g, r, k) - x } else { x - x_in(g, r, k) };
        if base + k != at.index.0 && d > 0.5 && best.is_none_or(|b| d < b.0) {
            best = Some((d, k));
        }
    }
    if let Some((_, k)) = best {
        return CCursor { index: CharIndex(base + k), prefer_next_row: k == 0 };
    }
    // at the side of the row: on the row after it or before it, whichever comes there
    let rtl = n > 0 && x_in(g, r, 0) > x_in(g, r, n);
    if right != rtl {
        let next = base + n + usize::from(g.rows[r].ends_with_newline);
        CCursor { index: CharIndex(next.min(total)), prefer_next_row: true }
    } else {
        CCursor::new(base.saturating_sub(1))
    }
}

/// The caret on screen (in the galley's coordinates): as high as the letters there.
fn caret_rect(ui: &egui::Ui, g: &Galley, at: CCursor, font: &FontId) -> Rect {
    let (r, x) = caret(g, at);
    let Some(row) = g.rows.get(r) else { return Rect::from_min_size(pos2(0.0, 0.0), vec2(1.0, font.size)) };
    let k = g.layout_from_cursor(at).column.0;
    let near = row.glyphs.get(k.saturating_sub(1)).or(row.glyphs.get(k));
    let (top, height) = match near {
        Some(gl) => (gl.pos.y - gl.font_ascent, gl.font_height),
        None => {
            let f = face(ui, font);
            ((row.size.y - f.height) / 2.0, f.height)
        }
    };
    Rect::from_min_size(pos2(x, row.pos.y + top), vec2(1.0, height))
}

/// Whether the caret goes to the left of its place, as in right-to-left text: it's over the
/// letter that comes next then, and never over the one that was typed last. (A Hebrew י is
/// hardly wider than the caret.)
fn leans_left(g: &Galley, extra: &Extra, at: CCursor) -> bool {
    let l = g.layout_from_cursor(at);
    let next = |r: usize| Some((g.rows.get(r)?.glyphs.get(l.column.0)?.pos.x, *extra.boxes.get(r)?.get(l.column.0)?));
    match next(l.row) {
        Some((x, (left, w))) if w > 0.0 => x > left + w / 2.0,
        _ => extra.rtl.get(l.row).is_some_and(|r| *r),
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
    boxes: Vec<Arc<[(f32, f32)]>>,
}

impl Shown {
    /// Where the characters `sel` are on screen: from left to right, and the line they stand on.
    /// (One for each row they're in.)
    pub fn lines(&self, sel: Range<usize>) -> Vec<(egui::Rangef, f32)> {
        let mut out = vec![];
        for (ri, (base, n)) in row_starts(&self.galley).into_iter().enumerate() {
            let (lo, hi) = (sel.start.max(base), sel.end.min(base + n));
            let row = &self.galley.rows[ri];
            let x = (lo..hi.max(lo)).filter_map(|k| self.boxes.get(ri)?.get(k - base)).fold(None, |x: Option<(f32, f32)>, b| {
                let (l, r) = x.unwrap_or((b.0, b.0 + b.1));
                Some((l.min(b.0), r.max(b.0 + b.1)))
            });
            if let Some((l, r)) = x {
                let left = self.pos.x + row.pos.x;
                out.push((egui::Rangef::new(left + l, left + r), self.pos.y + row.pos.y + row.glyphs.get(lo - base).map_or(row.size.y, |g| g.pos.y)));
            }
        }
        out
    }

    /// The character under a place on screen.
    pub fn at(&self, p: egui::Pos2) -> Option<usize> {
        let p = p - self.pos;
        let r = self.galley.rows.iter().position(|r| (r.pos.y..r.pos.y + r.size.y).contains(&p.y))?;
        let (base, _) = row_starts(&self.galley)[r];
        let row = &self.galley.rows[r];
        row.glyphs.iter().enumerate().position(|(k, gl)| {
            let from = row.pos.x + gl.pos.x;
            // (of a right-to-left letter this is its right edge)
            let next = row.pos.x + row.x_offset(CharIndex(k + 1));
            let to = if next < from && gl.advance_width > 0.0 { from - gl.advance_width } else { from + gl.advance_width };
            (from.min(to)..from.max(to)).contains(&p.x)
        }).map(|k| base + k)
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

/// `open`: it has no frame of its own, so what's selected can be painted behind the letters.
fn show(ui: &mut egui::Ui, text: &mut String, font: FontId, multiline: bool, salt: &str, looks: &dyn Fn(&str) -> Rc<Looks>, open: bool, cfg: impl FnOnce(egui::TextEdit) -> egui::TextEdit) -> Shown {
    let id = ui.make_persistent_id(("bidi_edit", salt));
    // then the arrows, the caret and the selection are done here: egui takes every row to go
    // from left to right
    let first = looks(text);
    let own = first.needs_more(ui, text, &font);
    let focused = ui.memory(|m| m.has_focus(id));
    let before = egui::TextEdit::load_state(ui.ctx(), id);
    let mut moves: Vec<(Move, bool)> = vec![];
    if focused {
        // Ctrl+arrow goes by words, in the direction the line is read in
        let back = own && {
            let at = before.as_ref().and_then(|s| s.cursor.char_range()).map_or(0, |r| r.primary.index.0);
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
    let slot = ui.painter().add(egui::Shape::Noop);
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
    let resp = out.response.response.clone();
    let mut st = out.state.clone();
    let mut range = st.cursor.char_range();
    let was = before.as_ref().and_then(|s| s.cursor.char_range());
    // the same as egui does with the mouse, with the right idea of where the characters are
    let mut touched = false;
    if own && !resp.secondary_clicked() {
        if let (Some(p), Some(mut b)) = (resp.interact_pointer_pos(), before) {
            if !resp.changed() && b.cursor.pointer_interaction(ui, &resp, cursor_at(&g, p - pos), &g, ui.ctx().is_being_dragged(id)) {
                st.cursor = b.cursor;
                range = st.cursor.char_range();
                touched = true;
            }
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
            let at = cursor_at(&g, p - pos);
            let on_it = was.is_some_and(|r| !r.is_empty() && (r.sorted_cursors()[0].index..=r.sorted_cursors()[1].index).contains(&at.index));
            range = if on_it { was } else { Some(CCursorRange::one(at)) };
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    let total = text.chars().count();
    for (m, shift) in moves {
        let Some(r) = range else { break };
        let to = match m {
            Move::Side(right) if !shift && !r.is_empty() => {
                // to that side of what's selected
                let (p, s) = (caret(&g, r.primary), caret(&g, r.secondary));
                let ahead = if p.0 != s.0 { (p.0 > s.0) == right } else { (p.1 > s.1) == right };
                range = Some(CCursorRange::one(if ahead { r.primary } else { r.secondary }));
                continue;
            }
            Move::Side(right) => sideways(&g, r.primary, right, total),
            Move::Rows(by) => {
                let (row, x) = caret(&g, r.primary);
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
                    nearest(&g, to.clamp(0, g.rows.len() as i32 - 1) as usize, x)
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
    if moved || kept {
        st.cursor.set_char_range(range);
    }
    if moved {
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
            let over = |i: usize| !open || first.format(i).is_some_and(|f| f.background.a() > 0);
            let all: Vec<usize> = (a.index.0..b.index.0).collect();
            let mut behind = vec![];
            for run in all.chunk_by(|x, y| over(*x) == over(*y)) {
                let on_top = over(run[0]);
                let shapes = marked(&g, &extra.boxes, run[0]..run[run.len() - 1] + 1).into_iter().map(|m| egui::Shape::rect_filled(m.translate(shift), 0.0, if on_top { fill.gamma_multiply(0.5) } else { fill }));
                if on_top { painter.extend(shapes) } else { behind.extend(shapes) }
            }
            painter.set(slot, egui::Shape::Vec(behind));
        }
    }
    let mut caret = None;
    let jumped = full(was) != full(range) || resp.changed();
    if let Some(r) = range.filter(|_| has_focus) {
        let c = caret_rect(ui, &g, r.primary, &font).translate(shift);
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
                let left = (c.left() * ppp).round() / ppp - if leans_left(&g, &extra, r.primary) { w } else { 0.0 };
                painter.rect_filled(Rect::from_min_max(pos2(left, c.top()), pos2(left + w, c.bottom())), 0.0, stroke.color);
            }
            ui.ctx().request_repaint_after_secs((HALF - t % HALF) as f32);
        }
    }
    Shown { response: resp, galley: g, pos, pictures: extra.pictures.into_iter().map(|(i, r)| (i, r.translate(shift))).collect(), range, caret, moved: jumped, boxes: extra.boxes }
}

/// Where the characters `sel` are, as few rectangles as possible.
fn marked(g: &Galley, boxes: &[Arc<[(f32, f32)]>], sel: Range<usize>) -> Vec<Rect> {
    let mut out = vec![];
    for (ri, (base, n)) in row_starts(g).into_iter().enumerate() {
        let (lo, hi) = (sel.start.max(base), sel.end.min(base + n));
        let row = &g.rows[ri];
        let (top, bottom) = (row.pos.y, row.pos.y + row.size.y);
        let mut spans: Vec<(f32, f32)> = (lo..hi.max(lo)).filter_map(|k| boxes.get(ri)?.get(k - base)).map(|&(l, w)| (row.pos.x + l, row.pos.x + l + w)).collect();
        // a newline that's selected shows as a little at the end of its row
        if row.ends_with_newline && sel.contains(&(base + n)) {
            let end = x_in(g, ri, n);
            let back = n > 0 && x_in(g, ri, 0) > end;
            spans.push(if back { (end - 5.0, end) } else { (end, end + 5.0) });
        }
        spans.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut all: Vec<(f32, f32)> = vec![];
        for s in spans {
            match all.last_mut() {
                Some(m) if s.0 <= m.1 + 0.5 => m.1 = m.1.max(s.1),
                _ => all.push(s),
            }
        }
        out.extend(all.into_iter().map(|(l, r)| Rect::from_min_max(pos2(l, top), pos2(r, bottom))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(extra.boxes[0].len(), text.lines().next().unwrap().chars().count());
        // the first letter is at the right, and so is the cursor before it
        let (r, x) = caret(&g, CCursor::new(0));
        assert!(r == 0 && (x - 300.0).abs() < 1.0, "{x}");
        assert!(caret(&g, CCursor::new(1)).1 < x);
        // an English word in it goes the other way
        assert!(caret(&g, CCursor::new(6)).1 > caret(&g, CCursor::new(5)).1);
        // clicking on each place gives it back
        for i in 1..4 {
            let (r, x) = caret(&g, CCursor::new(i));
            assert_eq!(cursor_at(&g, vec2(x, g.rows[r].pos.y + 5.0)).index.0, i);
        }
    }

    #[test]
    fn the_caret_is_beside_what_was_typed() {
        let at = |text: &str| {
            let (g, extra) = laid(text, Looks::default());
            (0..=text.chars().count()).map(|i| if leans_left(&g, &extra, CCursor::new(i)) { '<' } else { '>' }).collect::<String>()
        };
        assert_eq!(at("לוי"), "<<<<");
        assert_eq!(at("abc"), ">>>>");
        // an English line with a Hebrew word in it, and the other way round
        assert_eq!(at("a לוי"), ">><<<>");
        assert_eq!(at("י ab"), "<<>><");
        // a line with nothing on it yet goes on like the one before
        assert_eq!(at("לוי\n"), "<<<<<");
        assert_eq!(at("ל\nab"), "<<>>>");
    }

    #[test]
    fn long_text_goes_on_the_next_row() {
        let text = "מילה ".repeat(40);
        let (g, _) = laid(&text, Looks::default());
        assert!(g.rows.len() > 3);
        assert_eq!(rows(&g).concat(), text);
        // a word that's too long is cut
        let text = format!("א {}", "x".repeat(200));
        let (g, _) = laid(&text, Looks::default());
        assert!(g.rows.len() > 2, "{:?}", rows(&g));
        assert!(g.rect.width() <= 301.0);
        assert_eq!(rows(&g).concat(), text);
        // down and up again, and past the ends
        let (r, x) = caret(&g, CCursor::new(5));
        assert_eq!(nearest(&g, r + 1, x).index.0 > 5, true);
    }

    #[test]
    fn lists_quotes_and_alignment() {
        let l = Line { indent: 55.0, hang: 4, ..Default::default() };
        let (g, _) = laid("  • a long item that goes on for more than a single row of the box", Looks { lines: vec![l], ..Default::default() });
        assert!(g.rows.len() == 2);
        // its text starts at the indent on both rows, the bullet is before that
        assert!((caret(&g, CCursor::new(4)).1 - 55.0).abs() < 1.0);
        assert!((g.rows[1].pos.x - 55.0).abs() < 1.0);
        let (g, extra) = laid("mid\nright\nquote\nולמה", Looks { lines: vec![Line { align: Some(Align::Center), ..Default::default() }, Line { align: Some(Align::Max), ..Default::default() }, Line { quote: 1, ..Default::default() }, Line { quote: 2, ..Default::default() }], ..Default::default() });
        let w = |r: usize| g.rows[r].size.x;
        assert!((g.rows[0].pos.x - (300.0 - w(0)) / 2.0).abs() < 1.0 && (g.rows[1].pos.x - (300.0 - w(1))).abs() < 1.0);
        assert!((g.rows[2].pos.x - QUOTE).abs() < 1.0);
        // one for each quote; next to Hebrew they're on the right
        assert_eq!(extra.bars.iter().map(|b| b.left().round()).collect::<Vec<_>>(), [5.0, 294.0, 281.0]);
        assert!((caret(&g, CCursor::new(16)).1 - (300.0 - 2.0 * QUOTE)).abs() < 1.0, "{:?}", caret(&g, CCursor::new(16)));
    }

    #[test]
    fn pictures_take_their_room() {
        let (g, extra) = laid("a\u{fffc}b", Looks { pictures: vec![(1, vec2(100.0, 60.0))], ..Default::default() });
        let (i, r) = extra.pictures[0];
        assert_eq!(i, 1);
        assert!((r.width() - 100.0).abs() < 0.1 && g.rows[0].size.y >= 60.0);
        assert!((caret(&g, CCursor::new(2)).1 - caret(&g, CCursor::new(1)).1 - 100.0).abs() < 1.5);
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

    #[test]
    fn arrows_go_where_they_point() {
        let (g, _) = laid("אב cd\nx", Looks::default());
        // from the right end leftwards: א, ב, the space, then cd from its right side
        let mut at = CCursor::new(0);
        let mut seen = vec![];
        for _ in 0..5 {
            at = sideways(&g, at, false, 7);
            seen.push(at.index.0);
        }
        assert_eq!(seen[..2], [1, 2]);
        assert!(seen.windows(2).all(|w| w[0] != w[1]));
        // and on to the next row
        let end = nearest(&g, 0, 0.0);
        assert_eq!(caret(&g, sideways(&g, end, false, 7)).0, 1);
    }
}
