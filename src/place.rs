//! Where everything in a mail goes: boxes below each other with margins that collapse, floats,
//! tables whose columns are as wide as what's in them asks for, rows of boxes: the way browsers
//! do it. (What's in a paragraph is placed in `lines`.)

use crate::cols::{self, Col, High};
use crate::css::{Fill, Len, Size};
use crate::frames::Round;
use crate::layout::{Ground, Item, Laid, Layer, LayerOf, View, points};
use crate::lines::{Look, LookKey, Para, line_job};
use crate::render::{Block, BoxStyle, Edge, Flex, Flow, Fmt, Img, Mark, Side, Spread, Table, VAlign};
use crate::select::TextLine;
use egui::text::LayoutJob;
use egui::{Align, Color32, Painter, Pos2, Rect, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Where the letters of the first and of the last line stand.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Bases {
    pub first: Option<f32>,
    /// (what's in a table doesn't count for this one)
    pub last: Option<f32>,
}

impl Bases {
    fn shift(self, by: f32) -> Bases {
        Bases { first: self.first.map(|b| b + by), last: self.last.map(|b| b + by) }
    }
}

pub(crate) fn merge(a: Bases, b: Bases) -> Bases {
    Bases { first: a.first.or(b.first), last: b.last.or(a.last) }
}

/// The room for a box.
#[derive(Clone, Copy, Debug)]
pub(crate) struct At {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// what percentages are of
    pub full: f32,
    /// it's exactly this wide, and its margins are counted already
    pub own: bool,
}

struct Float {
    rect: Rect,
    side: Side,
}

/// What a table's columns ask for.
struct Cols {
    cols: Vec<Col>,
    /// per cell in reading order: (row, first column, columns, rows)
    at: Vec<(usize, usize, usize, usize)>,
}

pub(crate) struct Lay<'l, 'i> {
    pub p: Painter,
    pub v: &'l mut View<'i>,
    /// what's quoted is brought out
    out: bool,
    sizes: &'l mut HashMap<String, Vec2>,
    pub items: Vec<Item>,
    links: Vec<String>,
    floats: Vec<Float>,
    pub bases: Bases,
    /// paragraphs so far
    pub count: usize,
    /// narrowest and widest useful width of a block, by its address (blocks don't move while
    /// they are being laid out)
    memo: HashMap<*const Block, (f32, f32)>,
    /// ... and how narrow it can be made in a page that's too narrow for the mail
    least: HashMap<*const Block, f32>,
    /// how many cells of tables this is in
    cells: usize,
    /// how wide the page is, and whether that's too narrow for the mail
    w: f32,
    pub tight: bool,
    /// how high the box is that things are being put in, if it says so
    high: Option<f32>,
    cols: HashMap<*const Table, Rc<Cols>>,
    pub paras: HashMap<*const Flow, Rc<Para>>,
    pub looks: HashMap<LookKey, Rc<Look>>,
    pub words: HashMap<(usize, String), f32>,
}

/// Two margins that meet become one.
fn collapse(a: f32, b: f32) -> f32 {
    if a >= 0.0 && b >= 0.0 { a.max(b) } else if a < 0.0 && b < 0.0 { a.min(b) } else { a + b }
}

const NOWHERE: [f32; 4] = [0.0; 4];
/// Room for words of some letters.
const NARROW: f32 = 60.0;

impl<'l, 'i> Lay<'l, 'i> {
    /// Lays out a mail for a page `w` wide.
    pub fn run(p: Painter, v: &'l mut View<'i>, blocks: &'l [Block], out: bool, sizes: &'l mut HashMap<String, Vec2>, w: f32) -> Laid {
        let mut l = Lay { p, v, out, sizes, items: vec![], links: vec![], floats: vec![], bases: Bases::default(), count: 0, memo: HashMap::new(), least: HashMap::new(), cells: 0, w, tight: false, high: None, cols: HashMap::new(), paras: HashMap::new(), looks: HashMap::new(), words: HashMap::new() };
        if l.measure_all(blocks).0 > w + 0.5 {
            // (now words that may be broken aren't, if that can be helped)
            l.tight = true;
            l.memo.clear();
            l.cols.clear();
        }
        let h = l.blocks(blocks, 0.0, 0.0, w, Ground::default(), false, false);
        let h = h.max(l.floats_end());
        // a table that can't get narrower sticks out, and so does what's higher than its box
        let (mut size, mut hidden) = (vec2(w, h), 0);
        for i in &l.items {
            match i {
                Item::Clip(_) => hidden += 1,
                Item::Unclip => hidden -= 1,
                i if hidden == 0 => size = i.rect().map_or(size, |r| size.max(r.max.to_vec2())),
                _ => {}
            }
        }
        Laid::new(size, l.items, l.links)
    }

    /// The width of a box at `x` that wants to be `w` wide and has `room`. It sticks out of what
    /// it's in, as in browsers, but not out of the page; and in a window that's too narrow for
    /// the mail everything gets narrower, as far as its words let it: `least` says how far.
    fn fit(&mut self, x: f32, w: f32, room: f32, least: impl FnOnce(&mut Self) -> f32) -> f32 {
        if w <= room {
            return w;
        }
        if self.tight { w.min(least(self).max(room)) } else { w.min((self.w - x).max(room)) }
    }

    /// How narrow a block can be made, margins included, without breaking its words.
    pub fn least(&mut self, b: &Block) -> f32 {
        if let Some(m) = self.least.get(&(b as *const _)) {
            return *m;
        }
        let inner = match b {
            Block::Space(_) | Block::Rule(_) => 0.0,
            Block::Quote { kids, .. } if self.out => self.least_all(kids),
            Block::Quote { .. } => 26.0,
            Block::Flow(f) => self.least_flow(f),
            Block::Box { kids, .. } => self.least_all(kids),
            Block::Table(t) => self.least_table(t),
            Block::Flex(f) => {
                let w: Vec<f32> = f.parts.iter().map(|p| self.least(&p.block)).collect();
                if f.wrap { w.iter().copied().fold(0.0, f32::max) } else { w.iter().sum::<f32>() + f.gap[0] * w.len().saturating_sub(1) as f32 }
            }
        };
        let m = style_of(b).map_or(inner, |st| {
            let mut w = inner + sides(st);
            // (words stick out of a box that's narrower than they are)
            let own = st.width.filter(|_| !matches!(b, Block::Table(_)));
            for l in [own, st.max_w] {
                if let Some(Len::Px(p)) = l {
                    w = w.min(outer(st, p, 0.0));
                }
            }
            w + st.margin[1].px() + st.margin[3].px()
        });
        self.least.insert(b as *const _, m);
        m
    }

    fn least_all(&mut self, kids: &[Block]) -> f32 {
        kids.iter().map(|k| self.least(k)).fold(0.0, f32::max)
    }

    /// The same for a table without its frame ...
    fn least_table(&mut self, t: &Table) -> f32 {
        let c = self.columns(t);
        self.least_cols(t, &c).iter().sum::<f32>() + Self::gaps(t, &c)
    }

    /// ... and for its columns.
    fn least_cols(&mut self, t: &Table, c: &Cols) -> Vec<f32> {
        let mut out = vec![0.0f32; c.cols.len()];
        let mut wide = vec![];
        for (cell, (_, ci, cs, _)) in t.rows.iter().flat_map(|r| &r.cells).zip(&c.at) {
            let mut w = self.least_all(&cell.kids) + sides(&cell.st);
            if let Some(Len::Px(p)) = cell.st.max_w {
                w = w.min(outer(&cell.st, p, 0.0));
            }
            if *cs > 1 { wide.push((*cs, *ci, w)) } else { out[*ci] = out[*ci].max(w) }
        }
        wide.sort_by_key(|w| (w.0, w.1));
        for (cs, ci, w) in wide {
            let real: Vec<usize> = (ci..ci + cs).filter(|i| c.cols[*i].real).collect();
            let n = real.len().max(1) as f32;
            let lack = w - t.gap[0] * (n - 1.0) - real.iter().map(|i| out[*i]).sum::<f32>();
            real.iter().for_each(|i| out[*i] += lack.max(0.0) / n);
        }
        out
    }

    fn floats_end(&self) -> f32 {
        self.floats.iter().map(|f| f.rect.bottom()).fold(0.0, f32::max)
    }

    /// Runs `f` with floats of its own; what it returns includes how far they reach down.
    fn own_floats(&mut self, f: impl FnOnce(&mut Self) -> f32, y: f32) -> f32 {
        let outer = std::mem::take(&mut self.floats);
        let h = f(self);
        let end = if self.floats.is_empty() { 0.0 } else { self.floats_end() - y };
        self.floats = outer;
        h.max(end)
    }

    /// Runs `f` apart from everything else: also what it draws, and where its lines stand.
    pub fn apart<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (R, Vec<Item>, Bases) {
        let (items, floats, bases) = (std::mem::take(&mut self.items), std::mem::take(&mut self.floats), std::mem::take(&mut self.bases));
        let r = f(self);
        self.floats = floats;
        (r, std::mem::replace(&mut self.items, items), std::mem::replace(&mut self.bases, bases))
    }

    /// Left and right edge of the room floats leave at height `y`, and where that changes.
    pub fn band(&self, y: f32, h: f32, x: f32, w: f32) -> (f32, f32, Option<f32>) {
        let (mut l, mut r, mut next) = (x, x + w, None::<f32>);
        for f in &self.floats {
            if f.rect.top() < y + h.max(1.0) && f.rect.bottom() > y + 0.01 && f.rect.right() > x && f.rect.left() < x + w {
                match f.side {
                    Side::Left => l = l.max(f.rect.right()),
                    Side::Right => r = r.min(f.rect.left()),
                }
                next = Some(next.map_or(f.rect.bottom(), |n| n.min(f.rect.bottom())));
            }
        }
        (l, r.max(l), next)
    }

    /// Top (0) or bottom (2) margin of a block, as one with those of its first or last children
    /// that touch it.
    fn margin(&self, b: &Block, side: usize, w: f32) -> f32 {
        let (mut most, mut least, mut b) = (0.0f32, 0.0f32, b);
        loop {
            let (m, inner) = match b {
                Block::Box { st, kids } => {
                    let touches = !st.root && st.float.is_none() && open_side(st, side) && (side == 0 || st.grows());
                    let mut flow = kids.iter().filter(|k| touches && float_of(k).is_none());
                    (st.margin[side].of(w), if side == 0 { flow.next() } else { flow.next_back() })
                }
                Block::Table(Table { st, .. }) | Block::Flex(Flex { st, .. }) => (st.margin[side].of(w), None),
                Block::Rule(m) => (*m, None),
                _ => (0.0, None),
            };
            (most, least) = (most.max(m), least.min(m));
            match inner {
                Some(k) => b = k,
                None => return most.min(1000.0) + least,
            }
        }
    }

    /// Stacks blocks. `top`/`bottom`: the first/last margin was already counted outside.
    #[allow(clippy::too_many_arguments)]
    fn blocks(&mut self, kids: &[Block], x: f32, y: f32, w: f32, on: Ground, top: bool, bottom: bool) -> f32 {
        let mut cy = y;
        let mut pending = 0.0;
        let mut first = true;
        for b in kids {
            if let Some(side) = float_of(b) {
                self.float(b, side, x, cy + pending, w, on);
                continue;
            }
            if matches!(b, Block::Quote { more: true, .. }) && !self.out {
                continue;
            }
            let (mt, mb) = (self.margin(b, 0, w), self.margin(b, 2, w));
            let gap = if first && top { 0.0 } else { collapse(pending, mt) };
            let h = self.block(b, x, cy + gap, w, on);
            if h == 0.0 && matches!(b, Block::Box { .. }) {
                pending = collapse(gap, mb); // an empty box: its margins are one
                continue;
            }
            cy += gap + h;
            pending = mb;
            first = false;
        }
        if !bottom {
            cy += pending.max(0.0);
        }
        (cy - y).max(0.0)
    }

    fn block(&mut self, b: &Block, x: f32, y: f32, w: f32, on: Ground) -> f32 {
        let y0 = y;
        let y = if style_of(b).is_some_and(|s| s.clear) { y.max(self.floats_end()) } else { y };
        match b {
            Block::Space(h) => *h,
            Block::Rule(_) => {
                // a groove, as browsers draw it
                let dark = self.v.dark && on.color.is_none();
                let edge = |l: u8, d: u8| Edge { w: 1.0, color: Color32::from_gray(if dark { d } else { l }), ..Default::default() };
                let (top, bottom) = (edge(0x9a, 0x66), edge(0xee, 0x44));
                self.items.push(Item::Border { rect: Rect::from_min_size(pos2(x, y), vec2(w, 2.0)), sides: [top, bottom, bottom, top], round: Round::NONE });
                2.0
            }
            Block::Flow(f) => self.flow(f, x, y, w, on),
            Block::Quote { more, kids } => {
                let mut top = 0.0;
                if !more {
                    self.items.push(Item::Quote { rect: Rect::from_min_size(pos2(x, y + 6.0), vec2(26.0, 13.0)) });
                    if !self.out {
                        return 25.0;
                    }
                    top = 32.0;
                }
                top + self.blocks(kids, x, y + top, w, on, false, false)
            }
            Block::Box { st, kids } => {
                let at = self.beside(b, st, x, y, w);
                at.y - y0 + self.boxed(st, kids, at, on, 0.0).y
            }
            Block::Table(t) => {
                let at = self.beside(b, &t.st, x, y, w);
                at.y - y0 + self.table(t, at, on, 0.0).y
            }
            Block::Flex(f) => {
                let at = self.beside(b, &f.st, x, y, w);
                at.y - y0 + self.flex(f, at, on, 0.0).y
            }
        }
    }

    /// The room for a box: one that floats don't reach into goes beside them if it fits there,
    /// else below.
    fn beside(&mut self, b: &Block, st: &BoxStyle, x: f32, y: f32, w: f32) -> At {
        let mut at = At { x, y, w, full: w, own: false };
        let table = matches!(b, Block::Table(_));
        if self.floats.is_empty() || !st.root && matches!(b, Block::Box { .. }) {
            return at;
        }
        let (min, max) = self.measure(b);
        let m = st.margin[1].of(w) + st.margin[3].of(w);
        let need = st.width.map_or(if table { max.min(w) } else { min }, |l| outer(st, l.of(w), w) + m).max(min).min(w);
        loop {
            let (l, r, next) = self.band(at.y, 1.0, x, w);
            match next {
                Some(n) if r - l < need - 0.5 => at.y = n,
                _ => {
                    (at.x, at.w) = (l, r - l);
                    return at;
                }
            }
        }
    }

    /// Width of a box when nothing but its contents decides, without its margins; and those.
    pub fn own_width(&mut self, b: &Block, w: f32) -> (f32, [f32; 4]) {
        let Some(st) = style_of(b) else { return (w, NOWHERE) };
        let m = [0, 1, 2, 3].map(|i| st.margin[i].of(w));
        let (min, max) = self.measure(b);
        let sides = st.margin[1].px() + st.margin[3].px();
        let (min, max) = (min - sides, max - sides);
        let room = (w - m[1] - m[3]).max(1.0);
        let mut own = st.width.map_or(max.min(room).max(min.min(room)), |l| outer(st, l.of(w), w));
        if let Some(l) = st.max_w {
            own = own.min(outer(st, l.of(w), w));
        }
        if let Some(l) = st.min_w {
            own = own.max(outer(st, l.of(w), w));
        }
        if matches!(b, Block::Table(_)) {
            own = own.max(min);
        }
        (self.fit(0.0, own, w, |l| l.least(b) - sides).max(0.0), m)
    }

    fn float(&mut self, b: &Block, side: Side, x: f32, y: f32, w: f32, on: Ground) {
        let (own, m) = self.own_width(b, w);
        let full = own + m[1] + m[3];
        let mut y = y.max(self.floats.iter().map(|f| f.rect.top()).fold(0.0, f32::max));
        if style_of(b).is_some_and(|s| s.clear) {
            y = y.max(self.floats_end());
        }
        let left = loop {
            let (l, r, next) = self.band(y, 1.0, x, w);
            match next {
                Some(n) if r - l + 0.6 < full => y = n,
                _ => break if side == Side::Left { l } else { r - full },
            }
        };
        let (s, items, _) = self.apart(|l| l.alone(b, At { x: left + m[3], y: y + m[0], w: own, full: w, own: true }, on, 0.0));
        self.items.extend(items);
        self.floats.push(Float { rect: Rect::from_min_size(pos2(left, y), vec2(full, s.y + m[0] + m[2])), side });
    }

    /// A box out of the normal flow, in the room it's given; at least `least` high.
    pub fn alone(&mut self, b: &Block, at: At, on: Ground, least: f32) -> Vec2 {
        match b {
            Block::Box { st, kids } => self.boxed(st, kids, at, on, least),
            Block::Table(t) => self.table(t, at, on, least),
            Block::Flex(f) => self.flex(f, at, on, least),
            _ => Vec2::ZERO,
        }
    }

    /// The left edge and the width of a box in the room it has. `fit`: the narrowest and widest
    /// its contents can use; `least`: how narrow they can be made.
    fn edges(&mut self, st: &BoxStyle, at: At, fit: impl FnOnce(&mut Self) -> (f32, f32), least: impl Fn(&mut Self) -> f32) -> (f32, f32) {
        if at.own {
            return (at.x, at.w);
        }
        let (ml, mr) = (st.margin[3].of(at.full), st.margin[1].of(at.full));
        let room = (at.w - ml - mr).max(1.0);
        let mut w = match st.width {
            Some(l) => outer(st, l.of(at.full), at.full),
            None if st.shrink => {
                let (min, max) = fit(self);
                let s = sides(st);
                (max + s).min(room).max(min + s)
            }
            // (an answer to an answer to an answer ...: there's no room left for a word, and
            // letters below each other are nothing to read)
            None if self.tight && room - sides(st) < NARROW => (least(self).min(NARROW) + sides(st)).max(room),
            None => room,
        };
        if let Some(m) = st.max_w {
            w = w.min(outer(st, m.of(at.full), at.full));
        }
        if let Some(m) = st.min_w {
            w = w.max(outer(st, m.of(at.full), at.full));
        }
        let w = self.fit(at.x + ml, w, room, |l| least(l) + sides(st)).max(0.0);
        (at.x + ml + spot(st, room - w), w)
    }

    /// A box without its vertical margins.
    fn boxed(&mut self, st: &BoxStyle, kids: &[Block], at: At, on: Ground, least: f32) -> Vec2 {
        let (bx, bw) = self.edges(st, at, |l| l.measure_all(kids), |l| l.least_all(kids));
        let pad = pads(st, at.full);
        let under = self.ground(st, on);
        let slot = self.items.len();
        self.items.push(Item::Later);
        let (ix, iy, iw) = (bx + pad[3], at.y + pad[0], (bw - pad[1] - pad[3]).max(0.0));
        let outside = std::mem::take(&mut self.bases);
        let around = if st.border_box { 0.0 } else { pad[0] + pad[2] };
        let part = st.tall.and(self.high).and_then(|_| self.part_of(st));
        let low = st.low.zip(self.high).map_or(0.0, |(p, h)| h * p / 100.0);
        let (height, most) = (part.unwrap_or(st.height).max(low), part.or(st.max_h).map(|m| m.max(low)));
        let inside = most.filter(|m| height >= *m).map(|m| (m + around - pad[0] - pad[2]).max(0.0));
        let was = std::mem::replace(&mut self.high, inside);
        let ih = if st.root || at.own {
            self.own_floats(|s| s.blocks(kids, ix, iy, iw, under, false, false), iy)
        } else {
            self.blocks(kids, ix, iy, iw, under, open_side(st, 0), open_side(st, 2) && st.grows())
        };
        self.high = was;
        let mut h = ih + pad[0] + pad[2];
        if let Some((mark, fmt)) = &st.marker {
            let look = self.look(fmt, "1.");
            if self.bases.first.is_none() {
                // nothing in it: a line of its own
                self.stand(iy + look.above);
                h = h.max(pad[0] + pad[2] + look.above + look.below);
            }
            let base = self.bases.first.unwrap_or(iy);
            self.marker(mark, fmt, &look, pos2(if st.rtl { ix + iw } else { ix }, base), st.rtl, under);
        }
        self.bases = merge(outside, self.bases);
        if height > 0.0 {
            h = h.max(height + around);
        }
        if let Some(m) = most {
            h = h.min((m + around).max(pad[0] + pad[2]));
        }
        let rect = Rect::from_min_size(pos2(bx, at.y), vec2(bw, h.max(least)));
        self.decorate(st, rect, slot, on);
        if let Some(l) = &st.link {
            let link = self.link(l);
            if !self.items[slot..].iter().any(|i| matches!(i, Item::Hit { .. })) {
                self.items.push(Item::Hit { rect, link });
            }
        }
        rect.size()
    }

    /// What stands beside a list item. `at`: where its text begins, and the line it stands on.
    fn marker(&mut self, mark: &Mark, fmt: &Fmt, look: &Rc<Look>, at: Pos2, rtl: bool, on: Ground) {
        if fmt.fade <= 0.0 || fmt.size < 0.5 {
            return;
        }
        let color = self.v.faint(self.v.color(fmt.color, on, false), fmt.fade, on);
        if let Mark::Text(t) = mark {
            // "1. ", which ends where the text begins
            let base = Self::base_of(&Fmt { raise: 0.0, ..fmt.clone() }, look);
            let tf = self.dressed(&Fmt { raise: 0.0, ..fmt.clone() }, look, base, color);
            let mut job = line_job();
            for (r, rtl) in crate::bidi::line_runs(t, rtl) {
                crate::bidi::push_run(&mut job, &t[r], &tf, rtl);
            }
            let g = self.p.layout_job(job.clone());
            let space = self.p.fonts_mut(|f| f.glyph_width(&look.font, ' '));
            let left = if rtl { at.x + space } else { at.x - space - g.size().x };
            let rect = Rect::from_min_size(pos2(left, at.y - look.above), vec2(g.size().x, look.above + look.below));
            self.items.push(Item::Line(Box::new(TextLine { jobs: vec![(pos2(left, at.y - base), job)], ..TextLine::new(rect) })));
            return;
        }
        let up = look.up;
        let third = (up * 2.0 / 3.0).floor();
        let size = ((third + 1.0) / 2.0).floor();
        let left = if rtl { at.x + third + 7.0 - size } else { at.x - third - 7.0 };
        let top = at.y - up + (3.0 * (up - third) / 2.0).floor();
        self.items.push(Item::Mark { rect: Rect::from_min_size(pos2(left, top), Vec2::splat(size)), kind: mark.clone(), color });
    }

    // -------------------------------------------------------------- looks

    /// What the contents of a box stand on.
    pub fn ground(&mut self, st: &BoxStyle, on: Ground) -> Ground {
        let page = self.v.page_bg;
        let on = self.v.fading(on, st.fade);
        let over = |c: Color32, g: Ground| Ground { color: Some(if c.a() == 255 { c } else { g.color.unwrap_or(page).blend(c) }), lost: false, ..g };
        let mut g = st.bg.map_or(on, |c| over(c, on));
        for b in st.back.iter().rev() {
            match &b.what {
                Fill::Gradient(d) => {
                    if let Some(c) = d.tone() {
                        g = over(c, g);
                    }
                }
                Fill::Picture(u) => {
                    let there = self.v.key(u).and_then(|k| Some((self.v.images.get(&k)?.1, self.v.images.tone(&k)?)));
                    match there {
                        // (small ones that aren't repeated are only somewhere on it)
                        Some((s, c)) if b.repeat == [true; 2] || s.x >= 300.0 || matches!(b.size, Size::Cover | Size::Of(Some(Len::Pct(100.0..)), _)) => g = over(c, g),
                        Some(_) => {}
                        None => g.lost = true,
                    }
                }
            }
        }
        g
    }

    /// What's behind a box that stands on `on`.
    fn filled(&self, st: &BoxStyle, rect: Rect, round: Round, on: Ground) -> Option<Item> {
        if st.fade <= 0.0 || st.bg.is_none() && st.back.is_empty() {
            return None;
        }
        let mut color = st.bg;
        let mut back = vec![];
        for b in st.back.iter().rev() {
            let what = match &b.what {
                Fill::Gradient(g) => match g.flat() {
                    // (mails keep dark themes off with a "gradient" from white to white)
                    Some(c) if back.is_empty() && b.size == Size::Of(None, None) => {
                        color = Some(color.map_or(c, |k| k.blend(c)));
                        continue;
                    }
                    _ => LayerOf::Gradient(g.clone()),
                },
                Fill::Picture(u) => match self.v.key(u) {
                    Some(k) => LayerOf::Picture(k),
                    None => continue,
                },
            };
            back.insert(0, Layer { what, size: b.size, pos: b.pos, repeat: b.repeat });
        }
        let color = color.map(|c| self.v.faint(c, st.fade, on));
        Some(Item::Fill { rect, color, back, edge: st.border.map(|e| e.w), round, fade: st.fade })
    }

    fn framed(&self, st: &BoxStyle, sides: [Edge; 4], rect: Rect, round: Round, on: Ground) -> Option<Item> {
        (st.fade > 0.0 && sides.iter().any(|b| b.w > 0.0 && b.color.a() > 0)).then(|| Item::Border { rect, sides: sides.map(|e| Edge { color: self.v.faint(e.color, st.fade, on), ..e }), round })
    }

    /// Background and frame of words in a line, which are drawn before them.
    pub fn dress(&mut self, st: &BoxStyle, rect: Rect, sides: [Edge; 4], round: Round, on: Ground) {
        self.items.extend(self.filled(st, rect, round, on));
        self.items.extend(self.framed(st, sides, rect, round, on));
        if let Some(l) = &st.link {
            let link = self.link(l);
            self.items.push(Item::Hit { rect, link });
        }
    }

    /// Background and frame of a box on `on`, whose contents are the items after `slot`.
    fn decorate(&mut self, st: &BoxStyle, rect: Rect, slot: usize, on: Ground) {
        let round = Round::of(&st.radius, rect);
        if let Some(f) = self.filled(st, rect, round, on) {
            self.items[slot] = f;
        }
        let end = self.items.len();
        self.cut_off(st, rect, slot..end);
        self.items.extend(self.framed(st, st.border, rect, round, on));
    }

    /// Hides what sticks out of a box that says so, and rounds off what's in its round corners.
    /// `items`: its place, and its contents after that.
    fn cut_off(&mut self, st: &BoxStyle, rect: Rect, items: Range<usize>) {
        if !st.clip {
            return;
        }
        let b = st.border.map(|e| e.w);
        let inner = Rect::from_min_max(rect.min + vec2(b[3], b[0]), rect.max - vec2(b[1], b[2]));
        let want = Round::of(&st.radius, rect).inside(b);
        if want != Round::NONE {
            for i in &mut self.items[items.start + 1..items.end] {
                // (what sticks out ends there, and has the same round corners)
                let (r, round) = match i {
                    Item::Fill { rect, back, round, .. } => {
                        if back.is_empty() && rect.intersect(inner).is_positive() {
                            *rect = rect.intersect(inner);
                        }
                        (*rect, round)
                    }
                    Item::Image { rect, round, cut, .. } => {
                        let seen = cut.unwrap_or(*rect).intersect(inner);
                        if seen.is_positive() && !inner.expand(0.5).contains_rect(*rect) {
                            *cut = Some(seen);
                        }
                        (cut.unwrap_or(*rect), round)
                    }
                    _ => continue,
                };
                let (a, b) = (points(r), points(inner));
                for i in 0..4 {
                    if (a[i].x - b[i].x).abs() < 1.5 && (a[i].y - b[i].y).abs() < 1.5 {
                        round.0[i] = round.0[i].max(want.0[i]);
                    }
                }
            }
        }
        let room = inner.expand(0.5);
        if self.items[items.start + 1..items.end].iter().filter_map(Item::rect).any(|r| !room.contains_rect(r)) {
            self.items.insert(items.end, Item::Unclip);
            self.items.insert(items.start + 1, Item::Clip(inner));
        }
    }

    pub fn link(&mut self, l: &str) -> usize {
        if self.links.last().is_none_or(|x| x != l) {
            self.links.push(l.to_string());
        }
        self.links.len() - 1
    }

    // -------------------------------------------------------------- how wide things are

    /// Narrowest and widest useful outer width, margins included.
    pub fn measure(&mut self, b: &Block) -> (f32, f32) {
        if let Some(m) = self.memo.get(&(b as *const _)) {
            return *m;
        }
        let inner = match b {
            Block::Space(_) => (0.0, 0.0),
            Block::Rule(_) => (2.0, 2.0),
            Block::Quote { more: true, .. } if !self.out => (0.0, 0.0),
            Block::Quote { kids, .. } => {
                let (a, b) = if self.out { self.measure_all(kids) } else { (0.0, 0.0) };
                (a.max(26.0), b.max(400.0))
            }
            Block::Flow(f) => self.measure_flow(f),
            Block::Box { kids, .. } => self.measure_all(kids),
            Block::Table(t) => self.measure_table(t, false),
            Block::Flex(f) => self.measure_flex(f),
        };
        let m = match style_of(b) {
            None => inner,
            Some(st) => {
                let own = sides(st);
                let (mut min, mut max) = (inner.0 + own, inner.1 + own);
                // a share of a room that isn't known yet: as much as there is
                if matches!(b, Block::Table(t) if still(t) && t.around) && matches!(st.width, Some(Len::Pct(_))) {
                    max = cols::WIDE;
                }
                if let Some(Len::Px(p)) = st.width {
                    let w = outer(st, p, 0.0);
                    // (only a table gets wider than it says when what's in it needs that)
                    (min, max) = if matches!(b, Block::Table(_)) { (min.max(w), min.max(w)) } else { (w, w) };
                }
                if let Some(Len::Px(p)) = st.max_w {
                    let cap = outer(st, p, 0.0);
                    (min, max) = (min.min(cap), max.min(cap));
                }
                if let Some(Len::Px(p)) = st.min_w {
                    let least = outer(st, p, 0.0);
                    (min, max) = (min.max(least), max.max(least));
                }
                let m = st.margin[1].px() + st.margin[3].px();
                (min + m, max + m)
            }
        };
        self.memo.insert(b as *const _, m);
        m
    }

    fn measure_all(&mut self, kids: &[Block]) -> (f32, f32) {
        let (mut min, mut max, mut row) = (0.0f32, 0.0f32, 0.0);
        for k in kids {
            let (a, b) = self.measure(k);
            min = min.max(a);
            // floats line up next to each other
            row = if float_of(k).is_some() { row + b } else { 0.0 };
            max = max.max(b).max(row);
        }
        (min, max)
    }

    fn columns(&mut self, t: &Table) -> Rc<Cols> {
        if let Some(c) = self.cols.get(&(t as *const _)) {
            return c.clone();
        }
        let still = still(t);
        let at = crate::render::grid(&t.rows);
        let n = at.iter().map(|a| a.1 + a.2).max().unwrap_or(1);
        let mut cols = vec![Col { real: still, ..Default::default() }; n];
        for (c, l) in cols.iter_mut().zip(&t.cols) {
            match l {
                Some(Len::Px(p)) if *p > 0.0 => *c = Col { max: *p, fixed: true, real: true, ..*c },
                Some(Len::Pct(p)) if *p > 0.0 => *c = Col { pct: Some(*p), real: true, ..*c },
                _ => {}
            }
        }
        // (whole columns count over the cells in a table whose columns don't mind them)
        let given: Vec<bool> = cols.iter().map(|c| c.fixed || c.pct.is_some()).collect();
        let (mut narrow, mut wide) = (vec![], vec![]);
        self.cells += 1;
        for (cell, (row, ci, cs, _)) in t.rows.iter().flat_map(|r| &r.cells).zip(&at) {
            if still && *row > 0 {
                break;
            }
            let own = |l: Option<Len>| if let Some(Len::Px(p)) = l { Some(outer(&cell.st, p, 0.0)) } else { None };
            let width = own(cell.st.width);
            let least = own(cell.st.min_w).filter(|_| !still);
            let most = own(cell.st.max_w).map(|m| m.max(least.unwrap_or(0.0)));
            let (mut min, mut max) = if still { (0.0, 0.0) } else { self.measure_all(&cell.kids) };
            let side = sides(&cell.st);
            min = (min + side).max(least.unwrap_or(0.0));
            max = width.unwrap_or(max + side);
            if let Some(m) = most {
                (min, max) = (min.min(m), max.min(m));
            }
            let pct = if let Some(Len::Pct(p)) = cell.st.width { Some(p).filter(|p| *p > 0.0) } else { None };
            let c = Col { min, max: max.max(min), pct, side: if still && pct.is_some() && !cell.st.border_box { side } else { 0.0 }, fixed: width.is_some(), real: true };
            if *cs > 1 {
                wide.push((*ci, *cs, c));
            } else if !still || !given[*ci] {
                narrow.push((*ci, c));
            }
        }
        self.cells -= 1;
        // a column that wide cells only reach over isn't there
        wide.sort_by_key(|(ci, cs, _)| (*cs, *ci));
        for (ci, ..) in &wide {
            cols[*ci].real = true;
        }
        for (ci, c) in narrow {
            cols[ci].add(&c);
        }
        for (ci, cs, c) in wide {
            let r = &mut cols[ci..ci + cs];
            if still { cols::span_fixed(r, &c, t.gap[0]) } else { cols::span(r, &c, t.gap[0]) }
        }
        // (there's no more than all of it)
        let all: f32 = cols.iter().filter_map(|c| c.pct).sum();
        let mut left = 100.0f32;
        for p in cols.iter_mut().filter_map(|c| c.pct.as_mut()) {
            *p = if still { *p * 100.0 / all.max(100.0) } else { p.min(left) };
            left -= *p;
        }
        for c in cols.iter_mut().filter(|_| still) {
            c.min = if c.fixed { c.max } else { 0.0 };
        }
        let c = Rc::new(Cols { cols, at });
        self.cols.insert(t as *const _, c.clone());
        c
    }

    // -------------------------------------------------------------- tables

    /// Column widths for a table whose columns share `inner`.
    fn share(&self, t: &Table, c: &Cols, inner: f32) -> Vec<f32> {
        if still(t) {
            // (a grid's columns stay as wide as they are)
            return cols::spread_fixed(&c.cols, inner, t.around);
        }
        let mut w = cols::spread(&c.cols, inner, true);
        let all: f32 = w.iter().sum();
        if all > inner {
            // doesn't fit even so: everything narrower
            w.iter_mut().for_each(|w| *w *= inner / all.max(1.0));
        }
        w
    }

    /// The room between all its columns and around them.
    fn gaps(t: &Table, c: &Cols) -> f32 {
        t.gap[0] * (c.cols.iter().filter(|c| c.real).count() as f32 + if t.around { 1.0 } else { -1.0 })
    }

    fn table(&mut self, t: &Table, at: At, on: Ground, least: f32) -> Vec2 {
        let st = &t.st;
        let full = at.full;
        let c = self.columns(t);
        let n = c.cols.len();
        let (side, gaps) = (sides(st), Self::gaps(t, &c));
        // (`normal`: how wide it would be if there was room)
        let (tx, tw, normal) = if at.own {
            (at.x, at.w, at.w.max(if self.tight { self.measure_table(t, true).0 + side } else { 0.0 }))
        } else {
            let (ml, mr) = (st.margin[3].of(full), st.margin[1].of(full));
            let room = (at.w - ml - mr).max(1.0);
            let (min, max) = self.measure_table(t, true);
            let (min, max) = (min + side, max + side);
            // what it would take without a width of its own
            let natural = max.clamp(min.min(room), room.max(min.min(room)));
            let mut tw = st.width.map_or(natural, |l| outer(st, l.of(full), full));
            if let Some(m) = st.max_w {
                tw = tw.min(outer(st, m.of(full), full));
            }
            if let Some(m) = st.min_w {
                tw = tw.max(outer(st, m.of(full), full));
            }
            let normal = tw.max(min);
            let tw = self.fit(at.x + ml, normal, room, |l| l.least_table(t) + side);
            (at.x + ml + spot(st, room - tw), tw, normal)
        };
        let above = self.blocks(&t.caption, tx, at.y, tw, on, false, false);
        let (at, least) = (At { y: at.y + above, ..at }, least - above);
        let pad = pads(st, full);
        let inner = |w: f32| (w - gaps - pad[1] - pad[3]).max(1.0);
        let widths = if self.tight && tw < normal - 0.01 {
            let w = self.share(t, &c, inner(normal));
            cols::squeeze(&w, &self.least_cols(t, &c), inner(tw))
        } else {
            self.share(t, &c, inner(tw))
        };
        let under = self.ground(st, on);
        let slot = self.items.len();
        self.items.push(Item::Later);
        // the left edge of every column; right-to-left tables start at the right
        let start = if t.around { t.gap } else { [0.0; 2] };
        let mut edge = vec![0.0; n];
        let mut cx = if st.rtl { tx + tw - pad[1] - start[0] } else { tx + pad[3] + start[0] };
        for i in 0..n {
            let gap = if c.cols[i].real { t.gap[0] } else { 0.0 };
            if st.rtl {
                cx -= widths[i];
                edge[i] = cx;
                cx -= gap;
            } else {
                edge[i] = cx;
                cx += widths[i] + gap;
            }
        }
        // how high it is itself, if it says so
        let tall = self.part_of(st);
        let around = if st.border_box { 0.0 } else { pad[0] + pad[2] };
        let high = tall.map_or(0.0, |h| h + around).max(least);
        struct Done<'c> {
            st: &'c BoxStyle,
            kids: &'c [Block],
            left: f32,
            w: f32,
            /// how high its contents are with their room
            h: f32,
            items: Range<usize>,
            row: usize,
            rows: usize,
            bases: Bases,
            /// what's in it stands on this, and it on that
            on: Ground,
            outer: Ground,
        }
        let mut done: Vec<Done> = vec![];
        let mut rows: Vec<High> = vec![];
        let mut were: Vec<f32> = vec![];
        // cells over several rows: how many, the first one, and how high they are to be
        let mut over: Vec<(usize, usize, f32)> = vec![];
        // where the letters stand in the cells of a row that share a line
        let mut lines: Vec<f32> = vec![];
        // the first row's letters stand there, or else on the bottom of what's in its cells
        let (mut shared, mut under_all) = (false, f32::INFINITY);
        let mut row_slots = vec![];
        let y0 = at.y + pad[0] + start[1];
        let mut cy = y0;
        let mut k = 0;
        let was = self.high.take();
        self.cells += 1;
        for (ri, r) in t.rows.iter().enumerate() {
            were.push(cy);
            row_slots.push(self.items.len());
            self.items.push(Item::Later);
            let mut row = High { h: r.st.height, pct: r.st.tall, fixed: r.st.height > 0.0 || r.st.tall.is_some(), begins: false };
            let (mut above, mut below) = (0.0f32, 0.0f32);
            let row_on = self.ground(&r.st, under);
            for cell in &r.cells {
                let (_, ci, cs, rs) = c.at[k];
                k += 1;
                let real: Vec<usize> = (ci..ci + cs.max(1)).filter(|i| c.cols[*i].real).collect();
                let cw = real.iter().map(|i| widths[*i]).sum::<f32>() + t.gap[0] * (real.len().max(1) - 1) as f32;
                let left = edge[if st.rtl { *real.last().unwrap_or(&ci) } else { ci }];
                let p = pads(&cell.st, tw);
                let start = self.items.len();
                self.items.push(Item::Later);
                let on = self.ground(&cell.st, row_on);
                let (ix, iy, iw) = (left + p[3], cy + p[0], (cw - p[1] - p[3]).max(0.0));
                let outside = std::mem::take(&mut self.bases);
                let ch = self.own_floats(|s| s.blocks(&cell.kids, ix, iy, iw, on, false, false), iy) + p[0] + p[2];
                let bases = std::mem::replace(&mut self.bases, outside);
                let says = if cell.st.border_box || cell.st.height == 0.0 { cell.st.height } else { cell.st.height + p[0] + p[2] };
                let want = ch.max(says);
                let base = (cell.st.valign == VAlign::Baseline).then(|| bases.first.map_or(ch, |b| b - cy));
                above = above.max(base.unwrap_or(0.0));
                if ri == 0 {
                    shared |= base.is_some() && bases.first.is_some();
                    under_all = under_all.min(p[2]);
                }
                if rs <= 1 {
                    row.h = row.h.max(want);
                    row.fixed |= says > 0.0 || cell.st.tall.is_some();
                    row.pct = row.pct.into_iter().chain(cell.st.tall).reduce(f32::max);
                    below = below.max(base.map_or(0.0, |b| ch - b));
                } else {
                    row.begins = true;
                    over.push((rs, ri, want));
                }
                done.push(Done { st: &cell.st, kids: &cell.kids, left, w: cw, h: ch, items: start..self.items.len(), row: ri, rows: rs, bases, on, outer: row_on });
            }
            lines.push(above);
            row.h = row.h.max(above + below);
            cy += row.h + t.gap[1];
            rows.push(row);
        }
        // (there's no more than all of it)
        let mut left = 100.0f32;
        for p in rows.iter_mut().filter_map(|r| r.pct.as_mut()) {
            *p = p.min(left);
            left -= *p;
        }
        // cells over several rows make those higher when they need it, and so does the table
        over.sort_by_key(|o| (o.0, o.1));
        for (n, first, want) in over {
            cols::taller(&mut rows[first..first + n], want, t.gap[1], true);
        }
        cols::taller(&mut rows, high - pad[0] - pad[2] - 2.0 * start[1], t.gap[1], false);
        let mut tops = vec![];
        let mut cy = y0;
        for r in &rows {
            tops.push(cy);
            cy += r.h + t.gap[1];
        }
        let th = (cy - if rows.is_empty() { 0.0 } else { t.gap[1] }) + start[1] + pad[2] - at.y;
        let th = th.max(high);
        for (i, r) in t.rows.iter().enumerate() {
            let (l, rt) = (tx + pad[3] + start[0], tx + tw - pad[1] - start[0]);
            let rect = Rect::from_min_max(pos2(l, tops[i]), pos2(rt, tops[i] + rows[i].h));
            if let Some(f) = self.filled(&r.st, rect, Round::NONE, under) {
                self.items[row_slots[i]] = f;
            }
        }
        let first = if shared { lines[0] } else { rows.first().map_or(0.0, |r| r.h) - under_all.min(th) };
        let bases = Bases { first: tops.first().map(|t| t + first), last: None };
        // (from the last to the first: what's put in for one doesn't move the others)
        for mut d in done.into_iter().rev() {
            let last = d.row + d.rows - 1;
            let full = tops[last] + rows[last].h - tops[d.row];
            // what's to be as high as the cell can be so now
            if (tall.is_some() || d.st.height > 0.0) && d.kids.iter().any(|k| style_of(k).is_some_and(|s| s.tall.is_some())) {
                let (p, y) = (pads(d.st, tw), were[d.row]);
                self.high = Some((full - p[0] - p[2]).max(0.0));
                let (h, items, bases) = self.apart(|s| s.own_floats(|s| s.blocks(d.kids, d.left + p[3], y + p[0], (d.w - p[1] - p[3]).max(0.0), d.on, false, false), y + p[0]));
                self.high = None;
                (d.h, d.bases) = (h + p[0] + p[2], bases);
                let n = items.len();
                self.items.splice(d.items.start + 1..d.items.end, items);
                d.items.end = d.items.start + 1 + n;
            }
            let moved = tops[d.row] - were[d.row];
            let down = match d.st.valign {
                VAlign::Middle => (full - d.h) / 2.0,
                VAlign::Bottom => full - d.h,
                VAlign::Baseline => lines[d.row] - d.bases.first.map_or(d.h, |b| b - were[d.row]),
                _ => 0.0,
            }
            .max(0.0);
            let by = vec2(0.0, (down + moved).round());
            if by.y != 0.0 {
                for i in &mut self.items[d.items.clone()] {
                    i.shift(by);
                }
            }
            let rect = Rect::from_min_size(pos2(d.left, tops[d.row]), vec2(d.w, full));
            let round = Round::of(&d.st.radius, rect);
            if let Some(f) = self.filled(d.st, rect, round, d.outer) {
                self.items[d.items.start] = f;
            }
            // (its frame goes behind the cells that come after it: they share their lines)
            self.items.extend(self.framed(d.st, d.st.border, rect, round, d.outer));
            self.cut_off(d.st, rect, d.items);
        }
        self.cells -= 1;
        self.high = was;
        self.bases = merge(self.bases, bases);
        // the lines cells share are half in one and half in the other
        let ys = |r: usize| if r < rows.len() { tops[r] } else { tops[r - 1] + rows[r - 1].h };
        let xs = |i: usize| if i < n && (i == 0 || !st.rtl) { edge[i] + if st.rtl { widths[i] } else { 0.0 } } else { edge[i - 1] + if st.rtl { 0.0 } else { widths[i - 1] } };
        for l in &t.lines.across {
            let (a, b, w) = (xs(l.from), xs(l.to), l.edge.w);
            let (a, b) = if st.rtl { (b - l.more[1], a + l.more[0]) } else { (a - l.more[0], b + l.more[1]) };
            let line = Rect::from_min_size(pos2(a, ys(l.at) - w / 2.0), vec2(b - a, w));
            self.items.extend(self.framed(st, [l.edge, Edge::default(), Edge::default(), Edge::default()], line, Round::NONE, on));
        }
        for l in &t.lines.down {
            let (a, b, w) = (ys(l.from) - l.more[0], ys(l.to) + l.more[1], l.edge.w);
            let line = Rect::from_min_size(pos2(xs(l.at) - w / 2.0, a), vec2(w, b - a));
            self.items.extend(self.framed(st, [Edge::default(), Edge::default(), Edge::default(), l.edge], line, Round::NONE, on));
        }
        let rect = Rect::from_min_size(pos2(tx, at.y), vec2(tw, th));
        self.decorate(st, rect, slot, on);
        rect.size() + vec2(0.0, above)
    }

    /// How high a box says it is: what a percentage is of may not be known.
    fn part_of(&self, st: &BoxStyle) -> Option<f32> {
        st.tall.zip(self.high).map(|(p, h)| h * p / 100.0).or((st.height > 0.0).then_some(st.height))
    }

    /// `measure` for the columns of a table and the room between them. `placed`: it's being laid
    /// out (before that, what's in a cell doesn't make the cell wider for its percentages' sake).
    fn measure_table(&mut self, t: &Table, placed: bool) -> (f32, f32) {
        let c = self.columns(t);
        let gaps = Self::gaps(t, &c);
        let (min, max) = cols::limits(&c.cols, placed || self.cells == 0);
        // (what's above it makes it wider only when it's a long word)
        let min = (min + gaps).max(self.measure_all(&t.caption).0 - sides(&t.st));
        (min, (max.min(4000.0) + gaps).max(min))
    }

    // -------------------------------------------------------------- rows of boxes

    /// How wide the parts of a row are without anything to share, and at least: margins included.
    fn flex_widths(&mut self, f: &Flex, iw: Option<f32>) -> Vec<(f32, f32)> {
        f.parts
            .iter()
            .map(|p| {
                let (min, max) = self.measure(&p.block);
                let Some(st) = style_of(&p.block) else { return (max, min) };
                let of = |l: Len| match (l, iw) {
                    (l, Some(w)) => Some(outer(st, l.of(w), w) + st.margin[1].of(w) + st.margin[3].of(w)),
                    (Len::Px(p), None) => Some(outer(st, p, 0.0) + st.margin[1].px() + st.margin[3].px()),
                    _ => None,
                };
                let mut w = p.basis.or(st.width).and_then(of).unwrap_or(max);
                if let Some(m) = st.max_w.and_then(of) {
                    w = w.min(m);
                }
                let mut least = if st.clip { 0.0 } else { min.min(st.width.and_then(of).unwrap_or(min)) }.max(st.min_w.and_then(of).unwrap_or(0.0));
                if iw.is_some() && self.tight {
                    least = least.min(self.least(&p.block));
                }
                (w, least)
            })
            .collect()
    }

    fn measure_flex(&mut self, f: &Flex) -> (f32, f32) {
        let w = self.flex_widths(f, None);
        let gaps = f.gap[0] * w.len().saturating_sub(1) as f32;
        let (max, min) = w.iter().fold((0.0, 0.0f32), |a, w| (a.0 + w.0.max(w.1), if f.wrap { a.1.max(w.1) } else { a.1 + w.1 }));
        (if f.wrap { min } else { min + gaps }, max + gaps)
    }

    fn flex(&mut self, f: &Flex, at: At, on: Ground, least: f32) -> Vec2 {
        let st = &f.st;
        let (bx, bw) = self.edges(st, at, |l| l.measure_flex(f), |l| f.parts.iter().map(|p| l.least(&p.block)).sum());
        let pad = pads(st, at.full);
        let under = self.ground(st, on);
        let slot = self.items.len();
        self.items.push(Item::Later);
        let (ix, iw) = (bx + pad[3], (bw - pad[1] - pad[3]).max(1.0));
        let wide = self.flex_widths(f, Some(iw));
        // the rows they make
        let mut rows: Vec<Range<usize>> = vec![];
        let mut used = 0.0;
        for (i, w) in wide.iter().enumerate() {
            let w = w.0.max(w.1);
            match rows.last_mut() {
                Some(r) if !f.wrap || used + f.gap[0] + w <= iw + 0.05 => {
                    r.end = i + 1;
                    used += f.gap[0] + w;
                }
                _ => {
                    rows.push(i..i + 1);
                    used = w;
                }
            }
        }
        let around = if st.border_box { pad[0] + pad[2] } else { 0.0 };
        let high = (st.height - around).max(least - pad[0] - pad[2]).max(0.0);
        let (one, top) = (rows.len() == 1, at.y + pad[0]);
        let mut cy = top;
        for (n, row) in rows.into_iter().enumerate() {
            cy += if n > 0 { f.gap[1] } else { 0.0 };
            let parts = &f.parts[row.clone()];
            let base: Vec<f32> = wide[row.clone()].iter().map(|w| w.0).collect();
            let min: Vec<f32> = wide[row].iter().map(|w| w.1).collect();
            let gaps = f.gap[0] * (parts.len() - 1) as f32;
            let free = iw - gaps - base.iter().zip(&min).map(|(b, m)| b.max(*m)).sum::<f32>();
            let weight: Vec<f32> = parts.iter().zip(&base).map(|(p, b)| if free >= 0.0 { p.grow } else { p.shrink * b }).collect();
            let widths = flexed(&base, &min, &weight, iw - gaps);
            let mut spare = iw - gaps - widths.iter().sum::<f32>();
            // margins that take what's left, else they're spread out
            let auto = |p: &crate::render::Part, i: usize| style_of(&p.block).is_some_and(|s| s.auto[i]);
            let takers = parts.iter().map(|p| usize::from(auto(p, 1)) + usize::from(auto(p, 3))).sum::<usize>();
            let each = if takers > 0 && spare > 0.0 { spare / takers as f32 } else { 0.0 };
            if takers > 0 || spare < 0.0 {
                spare = 0.0;
            }
            let n = parts.len() as f32;
            let (mut cx, between) = match f.spread {
                Spread::Start => (0.0, 0.0),
                Spread::Center => (spare / 2.0, 0.0),
                Spread::End => (spare, 0.0),
                Spread::Between if n > 1.0 => (0.0, spare / (n - 1.0)),
                Spread::Between => (0.0, 0.0),
                Spread::Around => (spare / n / 2.0, spare / n),
                Spread::Evenly => (spare / (n + 1.0), spare / (n + 1.0)),
            };
            struct Done {
                x: f32,
                h: f32,
                m: [f32; 4],
                own: f32,
                items: Vec<Item>,
                bases: Bases,
            }
            let mut done: Vec<Done> = vec![];
            for (p, w) in parts.iter().zip(&widths) {
                let m = style_of(&p.block).map_or(NOWHERE, |s| s.margin.map(|l| l.of(iw)));
                let own = (w - m[1] - m[3]).max(0.0);
                cx += if auto(p, 3) { each } else { 0.0 };
                let x = if st.rtl { ix + iw - cx - w } else { ix + cx } + m[3];
                let (s, items, bases) = self.apart(|l| l.alone(&p.block, At { x, y: 0.0, w: own, full: iw, own: true }, under, 0.0));
                done.push(Done { x, h: s.y, m, own, items, bases });
                cx += w + between + f.gap[0] + if auto(p, 1) { each } else { 0.0 };
            }
            // those on one line of text
            let line = parts.iter().zip(&done).filter(|(p, _)| p.align == Some(VAlign::Baseline)).map(|(_, d)| d.m[0] + d.bases.first.unwrap_or(d.h)).fold(0.0, f32::max);
            let lower = |p: &crate::render::Part, d: &Done| if p.align == Some(VAlign::Baseline) { line - d.m[0] - d.bases.first.unwrap_or(d.h) } else { 0.0 };
            let tall = parts.iter().zip(&done).map(|(p, d)| lower(p, d) + d.h + d.m[0] + d.m[2]).fold(if one { high } else { 0.0 }, f32::max);
            for (p, mut d) in parts.iter().zip(done) {
                let room = tall - d.m[0] - d.m[2];
                if p.align.is_none() && d.h < room - 0.5 {
                    // as high as the highest
                    let (s, items, bases) = self.apart(|l| l.alone(&p.block, At { x: d.x, y: 0.0, w: d.own, full: iw, own: true }, under, room));
                    (d.h, d.items, d.bases) = (s.y, items, bases);
                }
                let down = d.m[0]
                    + match p.align {
                        Some(VAlign::Middle) => (room - d.h) / 2.0,
                        Some(VAlign::Bottom) => room - d.h,
                        _ => lower(p, &d),
                    };
                let by = vec2(0.0, (cy + down).round());
                self.items.extend(d.items.into_iter().map(|mut i| {
                    i.shift(by);
                    i
                }));
                self.bases = merge(self.bases, d.bases.shift(by.y));
            }
            cy += tall;
        }
        let mut h = (cy - top).max(high);
        if let Some(m) = st.max_h {
            h = h.min((m - around).max(0.0)).max(least - pad[0] - pad[2]);
        }
        let rect = Rect::from_min_size(pos2(bx, at.y), vec2(bw, h + pad[0] + pad[2]));
        self.decorate(st, rect, slot, on);
        rect.size()
    }

    // -------------------------------------------------------------- pictures

    /// The words that stand in for a picture that isn't shown, in at most `w`.
    fn instead(&mut self, im: &Img, w: f32, on: Ground) -> Option<(LayoutJob, Vec2)> {
        if im.alt.is_empty() || im.fmt.size < 0.5 || im.fmt.fade <= 0.0 {
            return None;
        }
        let look = self.look(&im.fmt, &im.alt);
        let color = self.v.faint(self.v.color(im.fmt.color, on, im.link.is_some()), im.fmt.fade, on);
        let mut tf = self.dressed(&Fmt { raise: 0.0, ..im.fmt.clone() }, &look, look.up, color);
        (tf.valign, tf.line_height) = (Align::Center, Some(look.above + look.below));
        let mut job = LayoutJob::single_section(im.alt.clone(), tf);
        job.wrap.max_width = w.max(1.0);
        let rtl = crate::bidi::starts_rtl(&im.alt);
        job = crate::bidi::fix_job_dir(&self.p, job, Some(rtl));
        job.halign = if rtl { Align::RIGHT } else { Align::LEFT };
        let size = self.p.layout_job(job.clone()).size();
        Some((job, size))
    }

    /// How big a picture is, and what it's kept under.
    pub fn image_size(&mut self, im: &Img, avail: Option<f32>) -> (Vec2, Option<String>) {
        let key = self.v.key(&im.src);
        let real = key.as_deref().and_then(|k| {
            if let Some((_, s)) = self.v.images.get(k) {
                self.sizes.insert(k.to_string(), s);
            }
            self.sizes.get(k).copied()
        });
        // percentages of nothing known yet: its own width
        let of = |l: Len| match (l, avail) {
            (Len::Px(p), _) => Some(p),
            (l, Some(a)) => Some(l.of(a)),
            _ => None,
        };
        let w = im.w.and_then(of).map(|w| w.max(im.min_w.and_then(of).unwrap_or(0.0)));
        let mut s = match (w, im.h, real) {
            (Some(w), Some(h), _) => vec2(w, h),
            (Some(w), None, Some(r)) => vec2(w, w * r.y / r.x.max(1.0)),
            (None, Some(h), Some(r)) => vec2(h * r.x / r.y.max(1.0), h),
            (None, None, Some(r)) => {
                let least = im.min_w.and_then(of).unwrap_or(0.0);
                if r.x < least { r * (least / r.x.max(1.0)) } else { r }
            }
            (w, h, None) => {
                // only its words, if it isn't on its way
                let gone = key.as_deref().is_none_or(|k| self.v.images.lost(k));
                let most = [w, avail, im.max_w.and_then(of)].into_iter().flatten().fold(4000.0, f32::min);
                let words = if gone { self.instead(im, most, Ground::default()).map_or(Vec2::ZERO, |i| i.1) } else { Vec2::ZERO };
                vec2(w.unwrap_or(words.x), h.unwrap_or(words.y))
            }
        };
        // smaller keeps the shape, but for a side that says how long it is
        if let Some(m) = im.max_w.and_then(of) {
            if s.x > m && s.x > 0.0 {
                s = vec2(m, if im.h.is_some() { s.y } else { s.y * m / s.x });
            }
        }
        if let Some(m) = im.max_h {
            if s.y > m && s.y > 0.0 {
                s = vec2(if im.w.is_some() { s.x } else { s.x * m / s.y }, m);
            }
        }
        if let Some(a) = avail {
            let w = self.fit(0.0, s.x, a, |_| 0.0);
            if s.x > w && s.x > 0.0 {
                s *= w / s.x;
            }
        }
        (s, key)
    }

    /// A picture in a line, at (0, 0).
    pub fn picture(&mut self, im: &Img, w: f32, on: Ground) -> (Vec2, Item) {
        let (size, key) = self.image_size(im, Some(w));
        let gone = key.as_deref().is_none_or(|k| self.v.images.lost(k));
        let alt = if gone && size.y >= 8.0 { self.instead(im, size.x + 0.5, on).map(|i| Box::new(i.0)) } else { None };
        let link = im.link.as_ref().map(|l| self.link(l));
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        (size, Item::Image { rect, round: Round::of(&im.radius, rect), key, alt, link, fit: im.fit, fade: im.fmt.fade, cut: None })
    }
}

/// How wide the parts of a row get. `min`: the least each can be; `weight`: how much of what's
/// left or missing it takes.
fn flexed(base: &[f32], min: &[f32], weight: &[f32], inner: f32) -> Vec<f32> {
    let n = base.len();
    let mut fixed: Vec<Option<f32>> = vec![None; n];
    loop {
        let open: Vec<usize> = (0..n).filter(|i| fixed[*i].is_none()).collect();
        let left = inner - (0..n).map(|i| fixed[i].unwrap_or(base[i])).sum::<f32>();
        let total: f32 = open.iter().map(|i| weight[*i]).sum();
        // (parts that add up to less than one only take that much)
        let left = if left > 0.0 && total < 1.0 { left * total } else { left };
        let of = |i: usize| base[i] + if total > 0.0 { left * weight[i] / total } else { 0.0 };
        let bad: Vec<usize> = open.iter().copied().filter(|i| of(*i) < min[*i] - 0.01).collect();
        if bad.is_empty() {
            return (0..n).map(|i| fixed[i].unwrap_or_else(|| of(i))).collect();
        }
        for i in bad {
            fixed[i] = Some(min[i]);
        }
    }
}

pub(crate) fn style_of(b: &Block) -> Option<&BoxStyle> {
    match b {
        Block::Box { st, .. } => Some(st),
        Block::Table(t) => Some(&t.st),
        Block::Flex(f) => Some(&f.st),
        _ => None,
    }
}

fn float_of(b: &Block) -> Option<Side> {
    style_of(b)?.float
}

/// No padding or border between a box and its contents on this side.
fn open_side(st: &BoxStyle, i: usize) -> bool {
    st.pad[i].of(100.0) == 0.0 && st.border[i].w == 0.0 && !st.root
}

/// `table-layout: fixed`: its columns don't mind what's in the cells.
fn still(t: &Table) -> bool {
    t.fixed && (t.st.width.is_some() || !t.around)
}

/// Padding and border at every side.
fn pads(st: &BoxStyle, full: f32) -> [f32; 4] {
    [0, 1, 2, 3].map(|i| st.pad[i].of(full) + st.border[i].w)
}

/// Left and right padding and borders.
fn sides(st: &BoxStyle) -> f32 {
    st.pad[1].px() + st.pad[3].px() + st.border[1].w + st.border[3].w
}

/// A `width` as the whole box's width.
fn outer(st: &BoxStyle, width: f32, w: f32) -> f32 {
    let around = st.pad[1].of(w) + st.pad[3].of(w) + st.border[1].w + st.border[3].w;
    if st.border_box { width.max(around) } else { width + around }
}

/// Where a box goes in the `spare` room beside it.
fn spot(st: &BoxStyle, spare: f32) -> f32 {
    let k = match (st.auto[3], st.auto[1]) {
        (true, true) => 0.5,
        (true, false) => 1.0,
        (false, true) => 0.0,
        _ => st.place.to_factor(),
    };
    (spare * k).max(0.0).round()
}
