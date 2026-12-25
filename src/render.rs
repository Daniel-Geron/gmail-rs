//! Turns a mail's HTML into a small tree of blocks with their styles worked out (the CSS
//! cascade, old-style HTML attributes, direction, quoted text). `layout` places and draws it.

use crate::breaks::Wrap;
use crate::css::*;
use crate::folds::Sort;
use crate::html::{Decl, El, Node, Rule};
use egui::{Align, Color32};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct Fmt {
    pub size: f32,
    /// 400 is normal, 700 bold
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// a line above it
    pub over: bool,
    pub color: Option<Color32>,
    /// what those lines look like, and their color if it isn't the text's
    pub line: Dash,
    pub line_color: Option<Color32>,
    pub bg: Option<Color32>,
    /// how far it's above the line it stands on (`<sup>`), or below it
    pub raise: f32,
    /// one of `fonts`, or None for the app's own
    pub family: Option<u8>,
    /// line height; None: the font's own
    pub lh: Option<f32>,
    pub wrap: Wrap,
    pub spacing: f32,
    /// more room between words
    pub gap: f32,
    /// how much of it is to be seen: 0 to 1
    pub fade: f32,
    /// little capitals, in lines as high as for this size
    pub small: bool,
}

/// Gmail's line height for mail that doesn't set one.
const LINE: f32 = 1.5;
/// `font-size: small`
const SMALL: f32 = 13.0;

impl Default for Fmt {
    fn default() -> Self {
        // (what Gmail sets for every message: `small/1.5 Arial`)
        Fmt { size: SMALL, weight: 400, italic: false, underline: false, strike: false, over: false, color: None, line: Dash::Solid, line_color: None, bg: None, raise: 0.0, family: Some(crate::fonts::ARIAL), lh: Some(SMALL * LINE), wrap: Wrap::Words, spacing: 0.0, gap: 0.0, fade: 1.0, small: false }
    }
}

/// How a picture fills a frame of another shape (`object-fit`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Fit {
    #[default]
    Fill,
    Cover,
    Contain,
}

#[derive(Clone, Debug)]
pub struct Img {
    pub src: String,
    pub w: Option<Len>,
    pub h: Option<f32>,
    pub max_w: Option<Len>,
    pub min_w: Option<Len>,
    pub max_h: Option<f32>,
    pub link: Option<String>,
    pub alt: String,
    pub valign: VAlign,
    pub radius: Radii,
    pub fit: Fit,
    /// the looks of the words that stand in for it
    pub fmt: Fmt,
    /// and those of the text around it
    pub near: Fmt,
}

#[derive(Clone, Debug)]
pub enum Inline {
    Text { text: String, fmt: Fmt, link: Option<String> },
    Image(Box<Img>),
    /// A box in the line: a button, or columns made with `display: inline-block`.
    Object(Block),
    Break,
    /// Words with a frame, a background or room of their own, or in a font that makes their lines
    /// higher, up to the `Close` that belongs to it.
    Open(Box<BoxStyle>, Fmt),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum VAlign {
    Top,
    Middle,
    Bottom,
    #[default]
    Baseline,
    /// so far above the baseline
    Up(f32),
    /// its middle on the baseline
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Dash {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Double,
    /// none, and where cells share their lines the others' aren't drawn there either
    Hidden,
    // as if carved in or sticking out, with the light from the upper left
    Groove,
    Ridge,
    Inset,
    Outset,
}

/// One side of a border.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edge {
    pub w: f32,
    pub color: Color32,
    pub dash: Dash,
}

/// How round corners are, across and down: top left, top right, bottom right, bottom left.
pub type Radii = [[Len; 2]; 4];
const SQUARE: Radii = [[Len::ZERO; 2]; 4];

/// What stands beside a list item.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Disc,
    Circle,
    Square,
    Text(String),
}

/// Everything about a box but its contents. Sides are top, right, bottom, left.
#[derive(Clone, Debug)]
pub struct BoxStyle {
    pub bg: Option<Color32>,
    /// pictures and gradients behind it, the one on top first
    pub back: Vec<Back>,
    pub pad: [Len; 4],
    pub margin: [Len; 4],
    pub auto: [bool; 4],
    pub border: [Edge; 4],
    pub radius: Radii,
    pub width: Option<Len>,
    pub max_w: Option<Len>,
    pub min_w: Option<Len>,
    /// only as wide as what's in it (`width: fit-content`)
    pub shrink: bool,
    /// at least so high
    pub height: f32,
    /// so many percent of what it's in, if that says how high it is
    pub tall: Option<f32>,
    /// ... and at least so many
    pub low: Option<f32>,
    /// at most so high; what's below isn't shown
    pub max_h: Option<f32>,
    /// what's bigger than it is cut off
    pub clip: bool,
    pub border_box: bool,
    pub float: Option<Side>,
    pub clear: bool,
    /// its contents can't collapse margins with it or run around floats outside it
    pub root: bool,
    /// where it sits in its parent when it is narrower
    pub place: Align,
    pub marker: Option<(Mark, Fmt)>,
    pub rtl: bool,
    pub link: Option<String>,
    pub valign: VAlign,
    pub fade: f32,
}

const ZERO: [Len; 4] = [Len::ZERO; 4];

impl Default for BoxStyle {
    fn default() -> Self {
        BoxStyle { bg: None, back: vec![], pad: ZERO, margin: ZERO, auto: [false; 4], border: [Edge::default(); 4], radius: SQUARE, width: None, max_w: None, min_w: None, shrink: false, height: 0.0, tall: None, low: None, max_h: None, clip: false, border_box: false, float: None, clear: false, root: false, place: Align::Min, marker: None, rtl: false, link: None, valign: VAlign::Baseline, fade: 1.0 }
    }
}

impl BoxStyle {
    /// It's as high as what's in it.
    pub fn grows(&self) -> bool {
        self.height == 0.0 && self.max_h.is_none()
    }

    pub fn bordered(&self) -> bool {
        self.border.iter().any(|b| b.w > 0.0)
    }
    /// It has looks of its own.
    fn seen(&self) -> bool {
        self.bg.is_some() || !self.back.is_empty() || self.bordered()
    }
    /// Nothing to see and nothing that moves the contents.
    fn trivial(&self) -> bool {
        !self.seen() && self.pad == ZERO && self.margin == ZERO && !self.auto.contains(&true) && self.width.is_none() && self.max_w.is_none() && self.min_w.is_none() && !self.shrink && self.height == 0.0 && self.tall.is_none() && self.max_h.is_none() && self.float.is_none() && !self.clear && self.marker.is_none()
    }
    /// It takes room in the line even when there's nothing in it.
    pub fn edged(&self) -> bool {
        [1, 3].iter().any(|i| self.pad[*i] != Len::ZERO || self.margin[*i] != Len::ZERO || self.border[*i].w > 0.0)
    }
    /// Without what's at one of its sides (1: right, 3: left).
    fn open_at(mut self, side: usize) -> BoxStyle {
        (self.pad[side], self.margin[side], self.border[side]) = (Len::ZERO, Len::ZERO, Edge::default());
        for i in if side == 1 { [1, 2] } else { [0, 3] } {
            self.radius[i] = [Len::ZERO; 2];
        }
        self
    }
    /// Words in the line that aren't just words: a button, a tag.
    fn framed(&self) -> bool {
        self.pad != ZERO || self.margin[1] != Len::ZERO || self.margin[3] != Len::ZERO || self.bordered() || !self.back.is_empty() || self.bg.is_some() && self.radius != SQUARE
    }
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub st: BoxStyle,
    pub kids: Vec<Block>,
    pub colspan: usize,
    pub rowspan: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub st: BoxStyle,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub st: BoxStyle,
    pub rows: Vec<Row>,
    /// the room between its columns, and between its rows
    pub gap: [f32; 2],
    /// there's as much around the outside (a grid has none there)
    pub around: bool,
    /// `table-layout: fixed`
    pub fixed: bool,
    /// widths of whole columns
    pub cols: Vec<Option<Len>>,
    /// what's drawn between cells that share their lines
    pub lines: Lines,
    /// what stands above it, as wide as it is
    pub caption: Vec<Block>,
}

/// The lines in a table with `border-collapse: collapse`, and around it.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// above a row, from column to column
    pub across: Vec<Run>,
    /// before a column, from row to row
    pub down: Vec<Run>,
}

/// One line between cells: before the row or column `at`.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub at: usize,
    pub from: usize,
    pub to: usize,
    /// how much longer it is at its ends, where others cross it
    pub more: [f32; 2],
    pub edge: Edge,
}

/// Where a row of boxes leaves the room it doesn't need.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Spread {
    #[default]
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
}

/// A box in a row of them.
#[derive(Clone, Debug)]
pub struct Part {
    pub block: Block,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Option<Len>,
    pub align: Option<VAlign>,
}

#[derive(Clone, Debug)]
pub struct Flex {
    pub st: BoxStyle,
    pub parts: Vec<Part>,
    /// the room between them, and between their lines
    pub gap: [f32; 2],
    pub wrap: bool,
    pub spread: Spread,
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub items: Vec<Inline>,
    /// None: the side its text starts on
    pub align: Option<Align>,
    /// its lines are as wide as the room is, with more between the words
    pub full: bool,
    /// None: from its first letter, line by line
    pub rtl: Option<bool>,
    /// the looks of the block it is in, which its lines are at least as high as. (Size 0 and no
    /// height: the line is just as high as what's in it.)
    pub strut: Fmt,
    /// how far in the first line begins
    pub indent: Len,
    /// ends in "…" where there's no more room
    pub cut: bool,
    /// it's just a picture that's a block: no letters stand beside it
    pub pic: bool,
}

#[derive(Clone, Debug)]
pub enum Block {
    Flow(Flow),
    Box { st: BoxStyle, kids: Vec<Block> },
    Table(Table),
    Flex(Flex),
    /// an ordinary `<hr>`, and the room above and below it
    Rule(f32),
    /// Earlier messages quoted under a reply: hidden behind "•••" like Gmail does.
    /// what's hidden behind "•••"; `more` of it has no such button of its own
    Quote { more: bool, kids: Vec<Block> },
    Space(f32),
}

// ------------------------------------------------------------------ styles

#[derive(Clone, Copy, PartialEq)]
enum White {
    Normal,
    /// spaces and line ends as written
    Pre,
    /// only line ends as written
    Line,
}

#[derive(Clone, Copy)]
enum Line {
    Times(f32),
    Px(f32),
    Normal,
}

#[derive(Clone, Copy, PartialEq)]
enum List {
    None,
    Disc,
    Circle,
    Square,
    Number,
    /// a, b, c; big ones
    Letter(bool),
    /// i, ii, iii; big ones
    Roman(bool),
}

/// The inherited styles.
#[derive(Clone)]
struct St {
    fmt: Fmt,
    align: Option<Align>,
    /// `text-align: justify`
    full: bool,
    /// `<center>` and `align=`: these move boxes too, not just text
    place: Option<Align>,
    link: Option<String>,
    /// it's in an `<a>`, even if that leads nowhere
    anchor: bool,
    /// the block that what's in the line belongs to
    block: Option<Rc<St>>,
    white: White,
    nowrap: bool,
    breaks: Wrap,
    rtl: Option<bool>,
    line: Line,
    in_table: bool,
    /// text-transform: 1 upper, 2 lower, 3 capitalize
    case: u8,
    /// small letters are little capitals
    caps: bool,
    list: List,
    /// its marker is part of a list item's first line
    inside: bool,
    /// the font is just "monospace", whose letters browsers make smaller
    tiny: bool,
    indent: Len,
    /// `text-overflow: ellipsis`, for this block only
    cut: bool,
    // what a table says about all its cells
    gap: [f32; 2],
    collapse: bool,
    cellpad: f32,
    /// the lines it puts around them (`<table border>` or `rules`): at which sides, and how
    ruled: Option<([bool; 4], Dash, Color32)>,
    row_v: Option<VAlign>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Display {
    Inline,
    Block,
    InlineBlock,
    /// true: in the line
    Flex(bool),
    Grid(bool),
    Table(bool),
    /// rows on top (0), others (1), at the bottom (2)
    Group(usize),
    Row,
    Cell,
    Caption,
    Col,
}

impl Display {
    /// Something that only makes sense in a table.
    fn part(self) -> bool {
        matches!(self, Display::Group(_) | Display::Row | Display::Cell | Display::Caption | Display::Col)
    }
    /// What it is when it stands by itself: floating, or in a row of boxes.
    fn alone(self) -> Display {
        match self {
            Display::Flex(_) => Display::Flex(false),
            Display::Grid(_) => Display::Grid(false),
            Display::Table(_) => Display::Table(false),
            _ => Display::Block,
        }
    }
}

/// An element whose styles are worked out.
struct Styled {
    /// what its contents inherit
    st: St,
    b: BoxStyle,
    display: Display,
    decls: Vec<Decl>,
}

fn vertical(v: &str) -> Option<VAlign> {
    match v.trim().to_ascii_lowercase().as_str() {
        "top" | "text-top" => Some(VAlign::Top),
        "middle" | "center" | "absmiddle" => Some(VAlign::Middle),
        "bottom" | "text-bottom" => Some(VAlign::Bottom),
        "baseline" => Some(VAlign::Baseline),
        "-webkit-baseline-middle" => Some(VAlign::Line),
        _ => None,
    }
}

/// The two lines of `font-family` belong together: "monospace" alone makes letters smaller.
fn set_family(st: &mut St, v: &str) {
    st.fmt.family = crate::fonts::first(v);
    st.tiny = v.trim().eq_ignore_ascii_case("monospace");
}

fn dash(v: &str) -> Option<Dash> {
    Some(match v {
        "solid" => Dash::Solid,
        "dashed" => Dash::Dashed,
        "dotted" => Dash::Dotted,
        "double" => Dash::Double,
        "groove" => Dash::Groove,
        "ridge" => Dash::Ridge,
        "inset" => Dash::Inset,
        "outset" => Dash::Outset,
        "hidden" => Dash::Hidden,
        _ => return None,
    })
}

fn list_kind(v: &str) -> Option<List> {
    // (`type="A"` and `type="a"` are different things)
    Some(match v {
        "a" => List::Letter(false),
        "A" => List::Letter(true),
        "i" => List::Roman(false),
        "I" => List::Roman(true),
        "1" => List::Number,
        v => match v.to_ascii_lowercase().as_str() {
            "none" => List::None,
            "disc" => List::Disc,
            "circle" => List::Circle,
            "square" => List::Square,
            "decimal" | "decimal-leading-zero" => List::Number,
            "lower-alpha" | "lower-latin" => List::Letter(false),
            "upper-alpha" | "upper-latin" => List::Letter(true),
            "lower-roman" => List::Roman(false),
            "upper-roman" => List::Roman(true),
            _ => return None,
        },
    })
}

/// What stands beside the `n`th item.
fn mark(kind: List, n: i32) -> Option<Mark> {
    let case = |s: String, big: bool| if big { s.to_uppercase() } else { s };
    let text = match kind {
        List::None => return None,
        List::Disc => return Some(Mark::Disc),
        List::Circle => return Some(Mark::Circle),
        List::Square => return Some(Mark::Square),
        List::Letter(big) if n > 0 => {
            let (mut n, mut s) = (n, vec![]);
            while n > 0 {
                s.push(b'a' + ((n - 1) % 26) as u8);
                n = (n - 1) / 26;
            }
            case(s.iter().rev().map(|b| *b as char).collect(), big)
        }
        List::Roman(big) if (1..4000).contains(&n) => {
            let (mut n, mut s) = (n, String::new());
            for (v, r) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while n >= v {
                    s += r;
                    n -= v;
                }
            }
            case(s, big)
        }
        _ => n.to_string(),
    };
    Some(Mark::Text(text + "."))
}

// ------------------------------------------------------------------ compile

pub struct Compiler<'a> {
    css: &'a [Rule],
    /// pictures or text that refer to a remote server
    pub remote_images: bool,
    /// what's quoted is hidden, if anything is
    quotes: Option<Sort>,
    /// the nodes of the mail that are, and whether their "•••" is there already
    folded: std::collections::HashSet<usize>,
    more: bool,
    /// the number the last item of each open list had
    counts: Vec<i32>,
}

pub const BLOCK_TAGS: &[&str] = &["div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "menu", "dir", "li", "blockquote", "pre", "hr", "center", "section", "article", "header", "footer", "address", "figure", "figcaption", "nav", "aside", "main", "dl", "dt", "dd", "details", "summary", "fieldset", "legend", "body"];
pub const SKIP: &[&str] = &["head", "input", "select", "map", "area", "video", "audio", "canvas"];

/// The last declaration of a property, which is the one that counts.
fn find<'d>(decls: &'d [Decl], name: &str) -> Option<&'d str> {
    decls.iter().rev().find(|d| d.name == name).map(|d| d.value.trim())
}

/// `var(--x, red)`: mail has no variables here, so what stands in for them counts.
fn no_vars(v: &str) -> Option<String> {
    let mut s = v.to_string();
    while let Some(at) = s.find("var(") {
        let mut depth = 0;
        let end = at + s[at..].char_indices().find(|(_, c)| {
            depth += i32::from(*c == '(') - i32::from(*c == ')');
            *c == ')' && depth == 0
        })?.0;
        let other = s[at + 4..end].split_once(',')?.1.trim().to_string();
        s.replace_range(at..=end, &other);
    }
    Some(s)
}

/// The cells of a row that's being read, and what's in it without being in a cell.
#[derive(Default)]
struct Cells {
    cells: Vec<Cell>,
    blocks: Vec<Block>,
    flow: Vec<Inline>,
}

impl Cells {
    /// What isn't in a cell gets one of its own.
    fn close(&mut self, st: &St) {
        flush(&mut self.blocks, &mut self.flow, st);
        if !self.blocks.is_empty() {
            self.cells.push(Cell { st: BoxStyle { root: true, rtl: st.rtl == Some(true), ..Default::default() }, kids: std::mem::take(&mut self.blocks), colspan: 1, rowspan: 1 });
        }
    }
}

/// A table that's being read.
#[derive(Default)]
struct Parts {
    rows: [Vec<Row>; 3],
    cols: Vec<Option<Len>>,
    caption: Vec<Block>,
    /// cells outside a row
    loose: Cells,
}

impl Parts {
    /// Loose cells next to each other are a row.
    fn close(&mut self, st: &St, group: usize) {
        self.loose.close(st);
        if !self.loose.cells.is_empty() {
            let cells = std::mem::take(&mut self.loose.cells);
            self.rows[group].push(Row { cells, ..Default::default() });
        }
    }

    fn empty(&self) -> bool {
        self.rows.iter().all(|r| r.is_empty()) && self.caption.is_empty() && self.loose.cells.is_empty() && self.loose.blocks.is_empty() && self.loose.flow.is_empty()
    }

    /// The finished table.
    fn table(mut self, st: &St, b: BoxStyle, fixed: bool) -> Vec<Block> {
        self.close(st, 1);
        let mut out = vec![];
        let mut rows: Vec<Row> = self.rows.into_iter().flatten().collect();
        let mut b = b;
        if rows.iter().all(|r| r.cells.is_empty()) {
            // no cells: as big as it says, without any room between them
            out.append(&mut self.caption);
            b.height = b.height.max(rows.iter().map(|r| r.st.height).sum());
            if b.width.is_none() {
                b.width = Some(Len::Px(if b.seen() { 0.0 } else { 2.0 * st.gap[0] }));
            }
            out.push(Block::Box { st: b, kids: vec![] });
            return out;
        }
        let mut lines = Lines::default();
        if st.collapse {
            lines = share_lines(&mut rows, &mut b, fixed);
        } else {
            // (a row's lines are only drawn when cells share theirs)
            rows.iter_mut().for_each(|r| r.st.border = Default::default());
        }
        out.push(Block::Table(Table { st: b, rows, gap: if st.collapse { [0.0; 2] } else { st.gap }, around: true, fixed, cols: self.cols, lines, caption: self.caption }));
        out
    }
}

/// Which columns and rows each cell covers, in reading order: (row, first column, columns, rows).
pub fn grid(rows: &[Row]) -> Vec<(usize, usize, usize, usize)> {
    let mut at = vec![];
    let mut taken: Vec<usize> = vec![]; // per column: rows still covered from above
    for (ri, r) in rows.iter().enumerate() {
        let mut ci = 0;
        let mut now: Vec<(usize, usize, usize)> = vec![];
        for c in &r.cells {
            while taken.get(ci).is_some_and(|n| *n > 0) {
                ci += 1;
            }
            let rs = c.rowspan.min(rows.len() - ri);
            at.push((ri, ci, c.colspan, rs));
            now.push((ci, c.colspan, rs));
            ci += c.colspan;
        }
        for n in &mut taken {
            *n = n.saturating_sub(1);
        }
        for (c, cs, rs) in now {
            if taken.len() < c + cs {
                taken.resize(c + cs, 0);
            }
            for n in &mut taken[c..c + cs] {
                *n = (*n).max(rs - 1);
            }
        }
    }
    at
}

/// `border-collapse: collapse`: neighbors have one line between them, the strongest of theirs, and
/// each of them half its room. The table's own frame and those of its rows take part in it.
fn share_lines(rows: &mut [Row], st: &mut BoxStyle, fixed: bool) -> Lines {
    let mut at = grid(rows);
    let n = rows.len();
    // (columns only a wide colspan mentions, at the end, don't exist)
    let width = at.iter().map(|a| a.1 + if fixed { a.2 } else { 1 }).max().unwrap_or(0);
    at.iter_mut().for_each(|a| a.2 = a.2.min(width - a.1));
    let mut owner = vec![usize::MAX; n * width];
    // the lines above every cell and before it, and one more at the end
    let mut across = vec![Edge::default(); (n + 1) * width];
    let mut down = vec![Edge::default(); n * (width + 1)];
    let rank = |d: Dash| [Dash::Inset, Dash::Groove, Dash::Outset, Dash::Ridge, Dash::Dotted, Dash::Dashed, Dash::Solid, Dash::Double].iter().position(|x| *x == d);
    let join = |to: &mut Edge, e: Edge| {
        if to.dash == Dash::Hidden {
            return;
        }
        if e.dash == Dash::Hidden || e.w > to.w || e.w > 0.0 && e.w == to.w && rank(e.dash) > rank(to.dash) {
            *to = e;
        }
    };
    // the sides where a row starts and ends
    let (start, end) = if st.rtl { (1, 3) } else { (3, 1) };
    for (i, (b, (ri, ci, cs, rs))) in rows.iter().flat_map(|r| r.cells.iter().map(|c| c.st.border)).zip(&at).enumerate() {
        for c in *ci..ci + cs {
            join(&mut across[ri * width + c], b[0]);
            join(&mut across[(ri + rs) * width + c], b[2]);
        }
        for r in *ri..ri + rs {
            join(&mut down[r * (width + 1) + ci], b[start]);
            join(&mut down[r * (width + 1) + ci + cs], b[end]);
            owner[r * width + ci..r * width + ci + cs].fill(i);
        }
    }
    // (not through cells that reach over it)
    let inside = |a: usize, b: usize| owner[a] == owner[b] && owner[a] != usize::MAX;
    let frame = std::mem::take(&mut st.border);
    for (r, row) in rows.iter().enumerate() {
        let b = row.st.border;
        for c in 0..width {
            let k = r * width + c;
            if r == 0 || !inside(k, k - width) { join(&mut across[k], b[0]) }
            if r + 1 == n || !inside(k, k + width) { join(&mut across[k + width], b[2]) }
        }
        for (k, side) in [(0, start), (width, end)] {
            join(&mut down[r * (width + 1) + k], b[side]);
            join(&mut down[r * (width + 1) + k], frame[side]);
        }
    }
    for c in 0..width {
        join(&mut across[c], frame[0]);
        join(&mut across[n * width + c], frame[2]);
    }
    let half = |of: &mut dyn Iterator<Item = Edge>| Edge { w: of.map(|e| e.w).fold(0.0, f32::max) / 2.0, ..Default::default() };
    let sides = |ri: usize, ci: usize, cs: usize, rs: usize| {
        let mut b = [Edge::default(); 4];
        b[0] = half(&mut (ci..ci + cs).map(|c| across[ri * width + c]));
        b[2] = half(&mut (ci..ci + cs).map(|c| across[(ri + rs) * width + c]));
        b[start] = half(&mut (ri..ri + rs).map(|r| down[r * (width + 1) + ci]));
        b[end] = half(&mut (ri..ri + rs).map(|r| down[r * (width + 1) + ci + cs]));
        b
    };
    st.border = sides(0, 0, width, n);
    let mut each = at.iter();
    for r in rows {
        r.st.border = Default::default();
        for (c, (ri, ci, cs, rs)) in r.cells.iter_mut().zip(&mut each) {
            c.st.border = sides(*ri, *ci, *cs, *rs);
        }
    }
    // (neither side of a shared line is the one that's higher)
    for e in across.iter_mut().chain(&mut down) {
        e.dash = match e.dash {
            Dash::Inset => Dash::Ridge,
            Dash::Outset => Dash::Groove,
            d => d,
        };
    }
    // what's drawn: as long as it stays the same, it's one line
    let mut out = Lines::default();
    let wide = |r: usize, c: usize| [r.checked_sub(1), Some(r).filter(|r| *r < n)].into_iter().flatten().map(|r| down[r * (width + 1) + c].w).fold(0.0, f32::max) / 2.0;
    let high = |r: usize, c: usize| [c.checked_sub(1), Some(c).filter(|c| *c < width)].into_iter().flatten().map(|c| across[r * width + c].w).fold(0.0, f32::max) / 2.0;
    for r in 0..=n {
        let mut c = 0;
        while c < width {
            let (from, e) = (c, across[r * width + c]);
            while c < width && across[r * width + c] == e {
                c += 1;
            }
            if e.w > 0.0 {
                out.across.push(Run { at: r, from, to: c, more: [wide(r, from), wide(r, c)], edge: e });
            }
        }
    }
    for c in 0..=width {
        let mut r = 0;
        while r < n {
            let (from, e) = (r, down[r * (width + 1) + c]);
            while r < n && down[r * (width + 1) + c] == e {
                r += 1;
            }
            if e.w > 0.0 {
                out.down.push(Run { at: c, from, to: r, more: [-high(from, c), -high(r, c)], edge: e });
            }
        }
    }
    out
}

/// Puts a finished box where it belongs: into the line, or below what's there.
fn place(b: Block, in_line: bool, parent: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
    if in_line {
        flow.push(Inline::Object(b));
    } else {
        flush(out, flow, parent);
        out.push(b);
    }
}

impl<'a> Compiler<'a> {
    /// `quotes`: what the mail is, if what's quoted in it is to be hidden behind "•••".
    pub fn new(css: &'a [Rule], quotes: Option<Sort>) -> Self {
        Compiler { css, remote_images: false, quotes, folded: Default::default(), more: false, counts: vec![] }
    }

    /// The element's declarations, the winning ones last.
    fn decls(&self, el: &El, above: &[&El]) -> Vec<Decl> {
        let mut d: Vec<((bool, u32), Decl)> = vec![];
        for r in self.css {
            if r.matches(el, above) {
                d.extend(r.decls.iter().map(|x| ((x.important, r.spec), x.clone())));
            }
        }
        if let Some(s) = el.attr("style") {
            d.extend(crate::html::parse_decls(s).into_iter().map(|x| ((x.important, u32::MAX), x)));
        }
        d.sort_by_key(|(k, _)| *k);
        d.into_iter()
            .filter_map(|(_, mut d)| {
                if d.value.contains("var(") {
                    d.value = no_vars(&d.value)?;
                }
                crate::css::valid(&d.name, &d.value).then_some(d)
            })
            .collect()
    }

    pub fn compile(&mut self, root: &El) -> Vec<Block> {
        if let Some(sort) = self.quotes {
            self.folded = crate::folds::nodes(root, sort);
        }
        let rtl = root.attr("dir").filter(|d| d.eq_ignore_ascii_case("rtl")).map(|_| true);
        let st = St { fmt: Fmt::default(), align: None, full: false, place: None, link: None, anchor: false, block: None, white: White::Normal, nowrap: false, breaks: Wrap::Words, rtl, line: Line::Times(LINE), in_table: false, case: 0, caps: false, list: List::Disc, inside: false, tiny: false, indent: Len::ZERO, cut: false, gap: [0.0; 2], collapse: false, cellpad: 1.0, ruled: None, row_v: None };
        let mut out = vec![];
        let mut flow = vec![];
        self.children(root, &st, &mut vec![], &mut out, &mut flow);
        flush(&mut out, &mut flow, &st);
        out
    }

    fn children<'e>(&mut self, el: &'e El, st: &St, above: &mut Vec<&'e El>, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        above.push(el);
        // rows and cells without a table around them get one
        let mut parts = Parts::default();
        let mut kids = el.kids.iter().peekable();
        while let Some(k) = kids.next() {
            if !self.folded.contains(&crate::folds::key(k)) {
                self.child(k, st, above, &mut parts, out, flow);
                continue;
            }
            // what's hidden next to each other stays together
            close(&mut parts, st, out, flow);
            flush(out, flow, st);
            let (mut q, mut qf, mut qp) = (vec![], vec![], Parts::default());
            self.child(k, st, above, &mut qp, &mut q, &mut qf);
            while let Some(k) = kids.next_if(|k| self.folded.contains(&crate::folds::key(k))) {
                self.child(k, st, above, &mut qp, &mut q, &mut qf);
            }
            close(&mut qp, st, &mut q, &mut qf);
            flush(&mut q, &mut qf, st);
            if !q.is_empty() {
                out.push(Block::Quote { more: std::mem::replace(&mut self.more, true), kids: q });
            }
        }
        close(&mut parts, st, out, flow);
        above.pop();
    }

    fn child<'e>(&mut self, k: &'e Node, st: &St, above: &mut Vec<&'e El>, parts: &mut Parts, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        match k {
            Node::Text(t) if !parts.empty() && t.trim_ascii().is_empty() => {}
            Node::Text(t) => {
                close(parts, st, out, flow);
                text(t, st, flow);
            }
            Node::El(e) => {
                let Some(s) = self.style(e, st, above) else { return };
                if s.display.part() {
                    self.part(e, s, st, above, parts, 1);
                } else {
                    close(parts, st, out, flow);
                    self.styled(e, s, st, above, out, flow);
                }
            }
        }
    }

    /// Works out an element's styles. None if it isn't shown.
    fn style(&self, el: &El, parent: &St, above: &[&El]) -> Option<Styled> {
        let tag = el.tag.as_str();
        if SKIP.contains(&tag) {
            return None;
        }
        let decls = self.decls(el, above);
        let is = |k: &str, v: &str| find(&decls, k).is_some_and(|x| x.eq_ignore_ascii_case(v));
        if is("display", "none") || el.attr("hidden").is_some() {
            return None;
        }
        // (`overflow: auto` has a bar to scroll with in browsers; here all of it is shown)
        let clip = decls.iter().rev().find(|d| matches!(d.name.as_str(), "overflow" | "overflow-x" | "overflow-y")).is_some_and(|d| matches!(d.value.trim().to_ascii_lowercase().as_str(), "hidden" | "clip"));
        let least = |k: &str, most: f32| find(&decls, k).and_then(|v| parse_len(v, 14.0)).is_some_and(|l| matches!(l, Len::Px(p) if p <= most) || l.is_zero());
        if clip && (least("max-height", 1.0) || least("height", 0.0) && !decls.iter().any(|d| matches!(d.name.as_str(), "padding" | "padding-top" | "padding-bottom")) || least("max-width", 0.0) && least("width", 0.0)) {
            return None; // hidden preview text
        }
        let mut st = parent.clone();
        st.cut = false;
        let row_v = st.row_v.take();
        let mut b = BoxStyle { place: parent.place.unwrap_or(if parent.rtl == Some(true) { Align::Max } else { Align::Min }), clip, ..Default::default() };
        let mut display = match tag {
            "table" => Display::Table(false),
            "thead" => Display::Group(0),
            "tbody" => Display::Group(1),
            "tfoot" => Display::Group(2),
            "tr" => Display::Row,
            "td" | "th" => Display::Cell,
            "caption" => Display::Caption,
            "col" => Display::Col,
            "button" => Display::InlineBlock,
            t if BLOCK_TAGS.contains(&t) => Display::Block,
            _ => Display::Inline,
        };
        let f = &mut st.fmt;
        let mut vmargin = 0.0; // in em
        let cell = display == Display::Cell;
        let mut sized = false;
        // the lines under, through and above its words that are its own
        let (mut under, mut through, mut over) = (false, false, false);
        let (mut line, mut line_own) = (Dash::Solid, None);
        if matches!(tag, "code" | "tt" | "kbd" | "samp" | "pre") {
            f.family = Some(crate::fonts::MONO);
            st.tiny = true;
        }
        match tag {
            "b" | "strong" => f.weight = bolder(f.weight),
            "i" | "em" | "cite" | "var" | "dfn" | "address" => f.italic = true,
            "u" | "ins" => under = true,
            "s" | "strike" | "del" => through = true,
            "small" => f.size *= 0.83,
            "big" => f.size *= 1.2,
            "sup" => {
                f.raise += f.size / 3.0 + 1.0;
                f.size *= 0.83;
            }
            "sub" => {
                f.raise -= f.size / 5.0 + 1.0;
                f.size *= 0.83;
            }
            "abbr" | "acronym" if el.attr("title").is_some() => (under, line) = (true, Dash::Dotted),
            "mark" => (f.bg, f.color) = (Some(Color32::YELLOW), Some(Color32::BLACK)),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let (k, m) = [(2.0, 0.67), (1.5, 0.83), (1.17, 1.0), (1.0, 1.33), (0.83, 1.67), (0.67, 2.33)][(tag.as_bytes()[1] - b'1') as usize];
                f.size *= k;
                f.weight = 700;
                vmargin = m;
            }
            "p" | "dl" | "blockquote" => vmargin = 1.0,
            "hr" => vmargin = 0.5,
            "ul" | "ol" | "menu" | "dir" => {
                let outer = above.iter().filter(|e| matches!(e.tag.as_str(), "ul" | "ol" | "menu" | "dir")).count();
                vmargin = if outer > 0 { 0.0 } else { 1.0 };
                st.list = match (tag, outer) {
                    ("ol", _) => List::Number,
                    (_, 0) => List::Disc,
                    (_, 1) => List::Circle,
                    _ => List::Square,
                };
            }
            "pre" => {
                st.white = White::Pre;
                vmargin = 1.0;
            }
            "center" => {
                (st.align, st.full) = (Some(Align::Center), false);
                st.place = Some(Align::Center);
            }
            "nobr" => st.nowrap = true,
            "a" => {
                st.anchor = true;
                if let Some(h) = el.attr("href") {
                    let h = h.trim();
                    if !h.is_empty() && !h.starts_with('#') && !h.to_ascii_lowercase().starts_with("javascript:") {
                        st.link = Some(h.to_string());
                        f.color = Some(LINK);
                        under = true;
                    }
                }
            }
            "font" => {
                if let Some(c) = el.attr("color").and_then(parse_color) {
                    f.color = Some(c);
                }
                if let Some(s) = el.attr("size").and_then(html_font_size) {
                    f.size = s;
                    sized = true;
                }
                if let Some(v) = el.attr("face") {
                    set_family(&mut st, v);
                }
            }
            "th" => {
                f.weight = 700;
                (st.align, st.full) = (Some(Align::Center), false);
            }
            _ => {}
        }
        // the old attributes, which any style beats
        if let Some(d) = el.attr("dir") {
            st.rtl = match d.trim().to_ascii_lowercase().as_str() {
                "rtl" => Some(true),
                "ltr" => Some(false),
                "auto" => None,
                _ => st.rtl,
            };
        }
        b.bg = el.attr("bgcolor").and_then(parse_color);
        let mut back = Backs::attr(el.attr("background").unwrap_or(""));
        let attr_len = |k: &str| el.attr(k).and_then(|w| parse_len(w, 14.0)).filter(|l| l.of(100.0) > 0.0);
        if cell || matches!(tag, "table" | "img" | "hr" | "col") {
            b.width = attr_len("width");
        }
        if cell || matches!(tag, "table" | "img" | "tr") {
            match attr_len("height") {
                Some(Len::Px(h)) => b.height = h,
                Some(Len::Pct(p)) if tag != "img" => b.tall = Some(p),
                _ => {}
            }
        }
        b.border_box = tag == "table";
        let (mut bw, mut bs, mut bc) = ([None::<f32>; 4], [None::<Dash>; 4], [None::<Color32>; 4]);
        let number = |k: &str, none: f32| el.attr(k).map_or(none, |v| v.trim().trim_end_matches("px").parse::<f32>().unwrap_or(none)).clamp(0.0, 60.0);
        if tag == "table" {
            // `align` on what is around a table places the table; it doesn't reach the text in it
            if st.place.take().is_some() {
                st.align = None;
            }
            st.in_table = true;
            st.gap = [number("cellspacing", 2.0); 2];
            st.cellpad = number("cellpadding", 1.0);
            st.indent = Len::ZERO;
            let w = number("border", if el.attr("border").is_some() { 1.0 } else { 0.0 });
            let low = |k: &str| el.attr(k).map(|v| v.trim().to_ascii_lowercase());
            let own = el.attr("bordercolor").and_then(parse_color);
            let color = own.unwrap_or(Color32::from_gray(0x80));
            let around = |d: Dash| if own.is_some() { Dash::Solid } else { d };
            // which sides of the table, and which of its cells
            let frame = low("frame").and_then(|f| {
                Some(match f.as_str() {
                    "void" => [false; 4],
                    "above" => [true, false, false, false],
                    "below" => [false, false, true, false],
                    "hsides" => [true, false, true, false],
                    "vsides" => [false, true, false, true],
                    "lhs" => [false, false, false, true],
                    "rhs" => [false, true, false, false],
                    "box" | "border" => [true; 4],
                    _ => return None,
                })
            });
            let rules = low("rules").filter(|r| matches!(r.as_str(), "none" | "groups" | "rows" | "cols" | "all"));
            if let Some(on) = frame {
                // (of `border` and `frame` the one that's written last says how wide it is)
                let at = |k: &str| el.attrs.iter().position(|a| a.0 == k);
                bw = [Some(if at("border") > at("frame") { w } else { 1.0 }); 4];
                (bs, bc) = (on.map(|on| Some(if on { Dash::Solid } else { Dash::Hidden })), [Some(color); 4]);
            } else if w > 0.0 {
                (bw, bs, bc) = ([Some(w); 4], [Some(around(Dash::Outset)); 4], [Some(color); 4]);
            } else if rules.is_some() {
                bs = [Some(Dash::Hidden); 4];
            }
            // (its cells have their lines together then)
            st.collapse = rules.is_some();
            st.ruled = match rules.as_deref() {
                Some("all") => Some(([true; 4], Dash::Solid, color)),
                Some("rows") => Some(([true, false, true, false], Dash::Solid, color)),
                Some("cols") => Some(([false, true, false, true], Dash::Solid, color)),
                Some(_) => None,
                None => (w > 0.0).then(|| ([true; 4], around(Dash::Inset), color)),
            };
        }
        if cell {
            b.pad = [Len::Px(st.cellpad); 4];
            b.valign = row_v.unwrap_or(VAlign::Middle);
            st.nowrap |= el.attr("nowrap").is_some();
            if let Some((sides, d, c)) = st.ruled {
                (bw, bs, bc) = (sides.map(|on| Some(if on { 1.0 } else { 0.0 })), [Some(d); 4], [Some(c); 4]);
            }
        }
        if tag == "img" && number("border", 0.0) > 0.0 {
            // (in the color of the words around it, or of the link it's in)
            (bw, bs) = ([Some(number("border", 0.0)); 4], [Some(Dash::Solid); 4]);
        }
        if tag == "hr" {
            (bw, bs, bc) = ([Some(1.0); 4], [Some(Dash::Solid); 4], GROOVE.map(Some));
            if let Some(c) = el.attr("color").and_then(parse_color).or(el.attr("noshade").map(|_| Color32::from_gray(0xa9))) {
                (bc, b.bg) = ([Some(c); 4], Some(c));
            }
            match el.attr("size").and_then(|s| s.trim().parse::<f32>().ok()) {
                Some(s) if s <= 1.0 => bw[2] = Some(0.0),
                Some(s) => b.height = s - 2.0,
                None => {}
            }
            (b.auto[1], b.auto[3]) = match el.attr("align").and_then(html_align) {
                Some(Align::Min) => (true, false),
                Some(Align::Max) => (false, true),
                _ => (true, true),
            };
        }
        if matches!(tag, "img" | "table") {
            let (h, v) = (Len::Px(number("hspace", 0.0)), Len::Px(number("vspace", 0.0)));
            b.margin = [v, h, v, h];
        }
        if let Some(v) = el.attr("valign").and_then(vertical) {
            b.valign = v;
        }
        if let Some(a) = el.attr("align") {
            let low = a.trim().to_ascii_lowercase();
            match (tag, low.as_str()) {
                ("table" | "img", "left") => b.float = Some(Side::Left),
                ("table" | "img", "right") => b.float = Some(Side::Right),
                ("table", "center") => (b.auto[1], b.auto[3]) = (true, true),
                ("table", _) => {}
                ("img", "middle") => b.valign = VAlign::Line,
                ("img", "bottom") => {}
                ("img", "texttop") => b.valign = VAlign::Top,
                ("img", "absbottom") => b.valign = VAlign::Bottom,
                ("img", a) => b.valign = vertical(a).unwrap_or_default(),
                _ => {
                    if let Some(a) = html_align(a) {
                        st.align = Some(a).filter(|_| low != "justify");
                        st.full = low == "justify";
                        st.place = Some(a);
                    }
                }
            }
        }
        // the font first: em lengths depend on its size
        for d in &decls {
            let v = d.value.trim();
            if v.eq_ignore_ascii_case("inherit") {
                continue;
            }
            match d.name.as_str() {
                "font-size" => {
                    if let Some(s) = font_size(v, parent.fmt.size) {
                        st.fmt.size = s;
                        sized = true;
                    }
                }
                "font-family" => set_family(&mut st, v),
                "font" => {
                    let t = tokens(v);
                    // (whatever it doesn't name is as it is by itself)
                    let (mut italic, mut w, mut caps) = (false, 400, false);
                    for (i, part) in t.iter().enumerate() {
                        let (first, line) = part.split_once('/').map_or((*part, None), |(a, b)| (a, Some(b)));
                        let is_size = first.starts_with(|c: char| c.is_ascii_digit() || c == '.') && !first.bytes().all(|b| b.is_ascii_digit()) || matches!(first, "xx-small" | "x-small" | "small" | "medium" | "large" | "x-large" | "xx-large" | "smaller" | "larger");
                        if is_size {
                            if let Some(s) = font_size(first, parent.fmt.size) {
                                st.fmt.size = s;
                                sized = true;
                            }
                            (st.fmt.italic, st.fmt.weight, st.caps) = (italic, w, caps);
                            // "14px / 20px Arial"
                            let mut rest = &t[i + 1..];
                            let line = match (line, rest.first()) {
                                (Some(l), _) if !l.is_empty() => Some(l),
                                (Some(_), Some(l)) => {
                                    rest = &rest[1..];
                                    Some(*l)
                                }
                                (None, Some(&"/")) => {
                                    let l = rest.get(1).copied();
                                    rest = rest.get(2..).unwrap_or_default();
                                    l
                                }
                                (None, Some(l)) if l.starts_with('/') => {
                                    rest = &rest[1..];
                                    Some(&l[1..])
                                }
                                _ => None,
                            };
                            st.line = Line::Normal;
                            if let Some(l) = line {
                                set_line(&mut st, l);
                            }
                            set_family(&mut st, &rest.join(" "));
                            break;
                        }
                        match part.to_ascii_lowercase().as_str() {
                            "italic" | "oblique" => italic = true,
                            "small-caps" => caps = true,
                            p => w = weight(p, parent.fmt.weight).unwrap_or(w),
                        }
                    }
                }
                _ => {}
            }
        }
        if st.tiny != parent.tiny && !sized {
            let s = &mut st.fmt.size;
            *s = match (st.tiny, *s) {
                (true, SMALL) => 12.0,
                (true, s) => s * 13.0 / 16.0,
                (false, 12.0) => SMALL,
                (false, s) => s * 16.0 / 13.0,
            };
        }
        let em = st.fmt.size;
        // the side lists are indented from (a direction set in CSS counts too)
        let rtl = find(&decls, "direction").map_or(st.rtl == Some(true), |d| d.eq_ignore_ascii_case("rtl"));
        let start = if rtl { 1 } else { 3 };
        if vmargin > 0.0 {
            (b.margin[0], b.margin[2]) = (Len::Px(vmargin * em), Len::Px(vmargin * em));
        }
        match tag {
            "blockquote" | "figure" => (b.margin[1], b.margin[3]) = (Len::Px(40.0), Len::Px(40.0)),
            "ul" | "ol" | "menu" | "dir" => b.pad[start] = Len::Px(40.0),
            "dd" => b.margin[start] = Len::Px(40.0),
            _ => {}
        }
        let len = |v: &str| parse_len(v, em);
        let some_len = |v: &str| parse_len(v, em).unwrap_or(Len::ZERO);
        let round = |v: &str| some_len(v).positive();
        let corner = |v: &str| {
            let t = tokens(v);
            t.first().map_or([Len::ZERO; 2], |x| [round(x), round(t.get(1).unwrap_or(x))])
        };
        let bwidth = |v: &str| match v {
            "thin" => Some(1.0),
            "medium" => Some(3.0),
            "thick" => Some(5.0),
            v => px(v, em),
        };
        let bline = |v: &str| {
            let t = tokens(v);
            (t.iter().find_map(|t| bwidth(t)), t.iter().find_map(|t| dash(&t.to_ascii_lowercase())), t.iter().filter(|t| bwidth(t).is_none()).find_map(|t| line_color(t)))
        };
        let (mut fade, mut height, mut min_height) = (1.0f32, (b.height > 0.0).then_some(b.height), 0.0f32);
        let mut contents = false;
        for d in &decls {
            let v = d.value.as_str();
            let low = v.trim().to_ascii_lowercase();
            if low == "inherit" {
                continue;
            }
            match d.name.as_str() {
                "color" => {
                    if let Some(c) = parse_color(v) {
                        st.fmt.color = Some(c);
                    } else if matches!(line_color(v), Some(Color32::TRANSPARENT)) {
                        st.fmt.color = Some(Color32::TRANSPARENT);
                    }
                }
                "background-color" => {
                    if line_color(v).is_some() || matches!(low.as_str(), "initial" | "unset" | "none") {
                        b.bg = line_color(v).filter(|c| c.a() > 0);
                    }
                }
                "background" => b.bg = back.all(v),
                "background-image" => back.images(v),
                "background-size" => back.size(v),
                "background-position" => back.position(v),
                "background-repeat" => back.repeat(v),
                "opacity" => fade = low.trim_end_matches('%').parse::<f32>().map_or(1.0, |o| if low.ends_with('%') { o / 100.0 } else { o }).clamp(0.0, 1.0),
                "visibility" => st.fmt.fade = if low == "visible" { 1.0 } else { 0.0 },
                "font-weight" => st.fmt.weight = weight(v, parent.fmt.weight).unwrap_or(st.fmt.weight),
                "font-style" => st.fmt.italic = low.contains("italic") || low.contains("oblique"),
                "line-height" => set_line(&mut st, v),
                "letter-spacing" => st.fmt.spacing = px(v, em).unwrap_or(0.0).clamp(-5.0, 60.0),
                "word-spacing" => st.fmt.gap = px(v, em).unwrap_or(0.0).clamp(-10.0, 100.0),
                "font-variant" | "font-variant-caps" => st.caps = low.contains("small-caps"),
                "text-transform" => {
                    st.case = match low.as_str() {
                        "uppercase" => 1,
                        "lowercase" => 2,
                        "capitalize" => 3,
                        _ => 0,
                    }
                }
                "text-decoration" | "text-decoration-line" => {
                    (under, through, over) = (low.contains("underline"), low.contains("line-through"), low.contains("overline"));
                    if d.name == "text-decoration" {
                        line = tokens(&low).into_iter().find_map(dash).unwrap_or_default();
                        line_own = tokens(&low).into_iter().filter(|t| !t.contains("line")).find_map(line_color);
                    }
                }
                "text-decoration-style" => line = dash(&low).unwrap_or_default(),
                "text-decoration-color" => line_own = line_color(v),
                "text-align" => {
                    let a = match low.as_str() {
                        "center" | "-webkit-center" => Some(Align::Center),
                        "right" | "-webkit-right" => Some(Align::Max),
                        "left" | "-webkit-left" => Some(Align::Min),
                        "end" => Some(if st.rtl == Some(true) { Align::Min } else { Align::Max }),
                        "start" | "justify" | "initial" => None,
                        _ => continue,
                    };
                    (st.align, st.full) = (a, low == "justify");
                    st.place = if low.starts_with('-') { a } else { None };
                }
                "text-indent" => st.indent = some_len(v),
                "direction" => st.rtl = Some(low == "rtl"),
                "white-space" => {
                    st.nowrap = matches!(low.as_str(), "nowrap" | "pre");
                    st.white = match low.as_str() {
                        "pre" | "pre-wrap" | "break-spaces" => White::Pre,
                        "pre-line" => White::Line,
                        _ => White::Normal,
                    };
                }
                "word-break" | "overflow-wrap" | "word-wrap" => match low.as_str() {
                    "break-all" => st.breaks = Wrap::Letters,
                    "anywhere" => st.breaks = Wrap::Loose,
                    "break-word" if d.name == "word-break" => st.breaks = Wrap::Loose,
                    "normal" | "keep-all" if d.name == "word-break" => st.breaks = Wrap::Words,
                    _ => {}
                },
                "text-overflow" => st.cut = low.contains("ellipsis") && clip,
                "list-style" | "list-style-type" => {
                    if let Some(k) = tokens(v).into_iter().find_map(list_kind) {
                        st.list = k;
                    }
                    st.inside = low.contains("inside") || st.inside && d.name == "list-style-type";
                }
                "list-style-position" => st.inside = low == "inside",
                "padding" => b.pad = four(v, some_len).unwrap_or(b.pad),
                "margin" => {
                    if let Some(m) = four(v, |x| (x.eq_ignore_ascii_case("auto"), some_len(x))) {
                        b.auto = m.map(|x| x.0);
                        b.margin = m.map(|x| x.1);
                    }
                }
                "width" => {
                    if let Some(l) = len(v) {
                        (b.width, b.shrink) = (Some(l), false);
                    } else if matches!(low.as_str(), "auto" | "initial" | "unset") {
                        (b.width, b.shrink) = (None, false);
                    } else if low.contains("-content") {
                        (b.width, b.shrink) = (None, true);
                    }
                }
                "max-width" => b.max_w = len(v),
                "min-width" => b.min_w = len(v),
                "height" => {
                    match len(v) {
                        Some(Len::Px(h)) => (height, b.tall) = (Some(h), None),
                        Some(Len::Pct(p)) => (height, b.height, b.tall) = (None, 0.0, Some(p)),
                        _ if matches!(low.as_str(), "auto" | "initial" | "unset") => (height, b.height, b.tall) = (None, 0.0, None),
                        _ => {}
                    }
                }
                "min-height" => {
                    (min_height, b.low) = match len(v) {
                        Some(Len::Pct(p)) => (0.0, Some(p)),
                        _ => (px(v, em).unwrap_or(0.0), None),
                    }
                }
                "max-height" => b.max_h = px(v, em),
                "box-sizing" => b.border_box = low == "border-box" || tag == "table",
                "border" => {
                    let (w, s, c) = bline(v);
                    (bw, bs, bc) = ([w; 4], [s; 4], [c; 4]);
                }
                "border-width" => bw = four(v, bwidth).unwrap_or(bw),
                "border-style" => bs = four(&low, dash).unwrap_or(bs),
                "border-color" => bc = four(v, line_color).unwrap_or(bc),
                "border-collapse" => st.collapse = low == "collapse",
                "border-spacing" => {
                    let g: Vec<f32> = tokens(v).iter().filter_map(|t| px(t, em)).collect();
                    if let Some(x) = g.first() {
                        st.gap = [*x, *g.get(1).unwrap_or(x)];
                    }
                }
                "border-radius" => {
                    let (x, y) = v.split_once('/').unwrap_or((v, v));
                    if let (Some(x), Some(y)) = (four(x, round), four(y, round)) {
                        b.radius = [0, 1, 2, 3].map(|i| [x[i], y[i]]);
                    }
                }
                "border-top-left-radius" => b.radius[0] = corner(v),
                "border-top-right-radius" => b.radius[1] = corner(v),
                "border-bottom-right-radius" => b.radius[2] = corner(v),
                "border-bottom-left-radius" => b.radius[3] = corner(v),
                "float" => {
                    b.float = match low.as_str() {
                        "left" | "inline-start" => Some(Side::Left),
                        "right" | "inline-end" => Some(Side::Right),
                        _ => None,
                    }
                }
                "clear" => b.clear = low != "none",
                "vertical-align" => {
                    b.valign = vertical(v).unwrap_or(match low.as_str() {
                        "super" => VAlign::Up(parent.fmt.size / 3.0 + 1.0),
                        "sub" => VAlign::Up(-parent.fmt.size / 5.0 - 1.0),
                        _ => len(v).map_or(b.valign, |l| VAlign::Up(l.of(st.fmt.lh.unwrap_or(em * 1.2)))),
                    })
                }
                "display" => {
                    contents = low == "contents";
                    display = match low.as_str() {
                        "inline" | "contents" => Display::Inline,
                        "inline-block" => Display::InlineBlock,
                        "inline-table" => Display::Table(true),
                        "inline-flex" => Display::Flex(true),
                        "inline-grid" => Display::Grid(true),
                        "flex" => Display::Flex(false),
                        "grid" => Display::Grid(false),
                        "table" => Display::Table(false),
                        "block" | "list-item" | "flow-root" => Display::Block,
                        "table-header-group" => Display::Group(0),
                        "table-row-group" => Display::Group(1),
                        "table-footer-group" => Display::Group(2),
                        "table-row" => Display::Row,
                        "table-cell" => Display::Cell,
                        "table-caption" => Display::Caption,
                        "table-column" | "table-column-group" => Display::Col,
                        _ => display,
                    }
                }
                n => {
                    if let Some(i) = n.strip_prefix("padding-").and_then(side) {
                        b.pad[i] = some_len(v);
                    } else if let Some(i) = n.strip_prefix("margin-").and_then(side) {
                        b.auto[i] = low == "auto";
                        b.margin[i] = some_len(v);
                    } else if let Some(r) = n.strip_prefix("border-") {
                        let (name, what) = r.split_once('-').unwrap_or((r, ""));
                        if let Some(i) = side(name) {
                            match what {
                                "" => (bw[i], bs[i], bc[i]) = bline(v),
                                "width" => bw[i] = bwidth(v),
                                "style" => bs[i] = dash(&low),
                                "color" => bc[i] = line_color(v),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        if b.float.is_some() {
            display = display.alone();
        }
        // things in the line don't fade by themselves here, so everything knows how much it does
        st.fmt.fade *= fade;
        b.fade = st.fmt.fade;
        // (its cells' lines have the color of its own)
        if let (true, Some((_, _, c)), Some(own)) = (tag == "table", &mut st.ruled, bc[0]) {
            *c = own;
        }
        for i in 0..4 {
            if let Some(d) = bs[i] {
                // (whole pixels, but never less than one)
                let w = if d == Dash::Hidden { 0.0 } else { bw[i].unwrap_or(3.0).clamp(0.0, 200.0) };
                b.border[i] = Edge { w: if w > 0.0 { w.floor().max(1.0) } else { 0.0 }, color: bc[i].or(st.fmt.color).unwrap_or(Color32::from_gray(0x80)), dash: d };
            }
        }
        if st.collapse && matches!(display, Display::Table(_)) {
            b.pad = ZERO;
        }
        // (Gmail doesn't let margins go below nothing)
        b.pad = b.pad.map(Len::positive);
        b.margin = b.margin.map(Len::positive);
        if let Some(h) = height {
            b.height = h.max(0.0);
        }
        // (what's higher than that sticks out of the box, or is cut off if it says so)
        b.max_h = b.max_h.into_iter().chain(height).reduce(f32::min).map(|h| h.max(min_height).max(0.0));
        b.height = b.height.max(min_height);
        b.root |= clip;
        b.back = back.done();
        if contents {
            b = BoxStyle { place: b.place, ..Default::default() };
        }
        // a line under or through words goes on in what's inside, but not in boxes of their own
        let f = &mut st.fmt;
        if b.float.is_some() || matches!(display, Display::InlineBlock | Display::Table(true) | Display::Flex(true) | Display::Grid(true)) {
            (f.underline, f.strike, f.over, f.line_color) = (false, false, false, None);
        }
        if under || through || over {
            (f.line, f.line_color) = (line, line_own.or(f.color));
        }
        f.underline |= under;
        f.strike |= through;
        f.over |= over;
        if display == Display::Inline {
            if tag != "img" {
                match b.valign {
                    VAlign::Up(by) => f.raise += by,
                    VAlign::Middle => f.raise += parent.fmt.size * 0.26 - f.size * 0.345,
                    _ => {}
                }
            }
        } else {
            f.raise = 0.0;
            f.bg = None;
        }
        if matches!(display, Display::Row | Display::Group(_)) {
            let own = el.attr("valign").is_some() || find(&decls, "vertical-align").is_some();
            st.row_v = if own { Some(b.valign) } else { row_v };
        }
        st.fmt.wrap = if st.nowrap { Wrap::Never } else { st.breaks };
        st.fmt.lh = match st.line {
            Line::Times(k) => Some(st.fmt.size * k),
            Line::Px(p) => Some(p),
            Line::Normal => None,
        };
        b.rtl = st.rtl == Some(true);
        if tag == "a" {
            b.link = st.link.clone();
        }
        st.block = (display == Display::Inline).then(|| parent.block.clone().unwrap_or_else(|| Rc::new(parent.clone())));
        Some(Styled { st, b, display, decls })
    }

    /// Reads an element whose styles are known.
    fn styled<'e>(&mut self, el: &'e El, s: Styled, parent: &St, above: &mut Vec<&'e El>, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let tag = el.tag.as_str();
        self.remote(&s.b);
        match tag {
            "br" => {
                if s.b.clear || el.attr("clear").is_some() {
                    flush(out, flow, parent);
                    out.push(Block::Box { st: BoxStyle { clear: true, ..Default::default() }, kids: vec![] });
                } else {
                    flow.push(Inline::Break);
                }
                return;
            }
            // a word may be cut here
            "wbr" => return flow.push(Inline::Text { text: "\u{200b}".into(), fmt: s.st.fmt, link: None }),
            "img" => return self.img(el, s, parent, out, flow),
            "hr" => return rule(s.b, parent, out, flow),
            _ => {}
        }
        let Styled { mut st, mut b, display, decls } = s;
        match display {
            Display::Inline => {
                let framed = b.framed();
                if !framed {
                    // just words
                    st.fmt.bg = b.bg.or(st.fmt.bg);
                    b = BoxStyle { rtl: b.rtl, ..Default::default() };
                }
                // a font makes the lines higher also where only what's inside has letters
                let look = |f: &Fmt| (f.size, f.lh, f.family, f.raise);
                let open = framed || look(&st.fmt) != look(&parent.fmt) && el.kids.iter().any(|k| matches!(k, Node::El(e) if e.tag != "br"));
                if open {
                    flow.push(Inline::Open(Box::new(b), st.fmt.clone()));
                }
                // (those of a quote in a quote are single)
                let marks = (tag == "q").then(|| if above.iter().filter(|e| e.tag == "q").count() % 2 == 0 { ["“", "”"] } else { ["‘", "’"] });
                marks.iter().for_each(|m| text(m[0], &st, flow));
                self.children(el, &st, above, out, flow);
                marks.iter().for_each(|m| text(m[1], &st, flow));
                if open {
                    flow.push(Inline::Close);
                }
            }
            Display::Table(in_line) => {
                let mut p = Parts::default();
                above.push(el);
                self.parts(el, &st, above, &mut p, 1);
                above.pop();
                let mut all = p.table(&st, b, find(&decls, "table-layout") == Some("fixed"));
                if in_line && all.len() == 1 {
                    flow.push(Inline::Object(all.remove(0)));
                } else {
                    flush(out, flow, parent);
                    out.append(&mut all);
                }
            }
            Display::Flex(in_line) if !find(&decls, "flex-direction").is_some_and(|v| v.contains("column")) => {
                let parts = self.flex_parts(el, &st, above);
                let gap = |k: &str, i: usize| find(&decls, k).or(find(&decls, "gap")).map(tokens).and_then(|t| t.get(i).or(t.first()).and_then(|v| px(v, st.fmt.size))).unwrap_or(0.0);
                let spread = match find(&decls, "justify-content") {
                    Some("center") => Spread::Center,
                    Some("flex-end" | "end" | "right") => Spread::End,
                    Some("space-between") => Spread::Between,
                    Some("space-around") => Spread::Around,
                    Some("space-evenly") => Spread::Evenly,
                    _ => Spread::Start,
                };
                let wrap = find(&decls, "flex-wrap").or(find(&decls, "flex-flow")).is_some_and(|v| v.contains("wrap") && !v.contains("nowrap"));
                let f = Flex { st: b, parts, gap: [gap("column-gap", 1), gap("row-gap", 0)], wrap, spread };
                place(Block::Flex(f), in_line, parent, out, flow);
            }
            Display::Grid(in_line) if find(&decls, "grid-template-columns").is_some_and(|v| v != "none") => {
                let gap = |k: &str, i: usize| find(&decls, k).or(find(&decls, "gap")).or(find(&decls, "grid-gap")).map(tokens).and_then(|t| t.get(i).or(t.first()).and_then(|v| px(v, st.fmt.size))).unwrap_or(0.0);
                let gap = [gap("column-gap", 1), gap("row-gap", 0)];
                let cols = columns(find(&decls, "grid-template-columns").unwrap_or(""), gap[0], st.fmt.size);
                let parts = self.flex_parts(el, &st, above);
                let mut rows: Vec<Row> = vec![];
                let mut at = 0;
                for (part, span) in parts.into_iter().zip(self.spans(el, &st, above)) {
                    let span = span.clamp(1, cols.len());
                    if rows.is_empty() || at + span > cols.len() {
                        rows.push(Row::default());
                        at = 0;
                    }
                    at += span;
                    rows.last_mut().unwrap().cells.push(Cell { st: BoxStyle { valign: VAlign::Top, root: true, ..Default::default() }, kids: vec![part.block], colspan: span, rowspan: 1 });
                }
                b.width = b.width.or((!in_line).then_some(Len::Pct(100.0)));
                b.border_box = false;
                place(Block::Table(Table { st: b, rows, gap, around: false, fixed: true, cols, lines: Lines::default(), caption: vec![] }), in_line, parent, out, flow);
            }
            _ => {
                let in_line = matches!(display, Display::InlineBlock | Display::Flex(true) | Display::Grid(true));
                if !in_line {
                    flush(out, flow, parent);
                } else {
                    st.place = None;
                }
                let (mut kids, mut f) = (vec![], vec![]);
                let list = matches!(tag, "ul" | "ol" | "menu" | "dir");
                if list {
                    self.counts.push(el.attr("start").and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(1) - 1);
                    if let Some(k) = el.attr("type").and_then(list_kind).filter(|_| !decls.iter().any(|d| d.name.starts_with("list-style"))) {
                        st.list = k;
                    }
                }
                let marker = if tag == "li" { self.marker(el, &st) } else { None };
                if let Some(Mark::Text(t)) = marker.as_ref().filter(|_| st.inside) {
                    f.push(Inline::Text { text: format!("{t}\u{a0}"), fmt: st.fmt.clone(), link: None });
                } else if marker.is_some() && st.inside {
                    f.push(Inline::Text { text: "•\u{a0} ".into(), fmt: st.fmt.clone(), link: None });
                } else {
                    b.marker = marker.map(|m| (m, st.fmt.clone()));
                }
                self.children(el, &st, above, &mut kids, &mut f);
                if in_line && b.trivial() && kids.is_empty() && f.iter().all(|i| matches!(i, Inline::Image(_))) {
                    flow.append(&mut f);
                    return;
                }
                flush(&mut kids, &mut f, &st);
                if tag == "li" {
                    // a Hebrew item without a direction of its own
                    b.rtl = st.rtl.unwrap_or_else(|| crate::bidi::starts_rtl(&plain_text_of(&kids)));
                }
                if list {
                    self.counts.pop();
                    if st.rtl.is_none() && b.pad[1] == Len::ZERO && kids.iter().any(|i| matches!(i, Block::Box { st, .. } if st.rtl && st.marker.is_some())) {
                        b.pad.swap(1, 3);
                    }
                }
                if in_line {
                    if !kids.is_empty() || !b.trivial() {
                        b.root = true;
                        flow.push(Inline::Object(Block::Box { st: b, kids }));
                    }
                } else if b.trivial() && !b.root {
                    // no use in a box nobody sees
                    out.append(&mut kids);
                } else if !kids.is_empty() || !b.trivial() {
                    out.push(Block::Box { st: b, kids });
                }
            }
        }
    }

    /// Whether it needs pictures from a server.
    fn remote(&mut self, b: &BoxStyle) {
        self.remote_images |= b.back.iter().any(|b| matches!(&b.what, Fill::Picture(u) if u.starts_with("http")));
    }

    fn marker(&mut self, el: &El, st: &St) -> Option<Mark> {
        let n = el.attr("value").and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or_else(|| self.counts.last().map_or(1, |n| n + 1));
        if let Some(c) = self.counts.last_mut() {
            *c = n;
        }
        let kind = el.attr("type").and_then(list_kind).unwrap_or(st.list);
        mark(kind, n)
    }

    // -------------------------------------------------------------- tables

    /// Reads what's in a table, or in a group of its rows.
    fn parts<'e>(&mut self, el: &'e El, st: &St, above: &mut Vec<&'e El>, p: &mut Parts, group: usize) {
        for k in &el.kids {
            match k {
                Node::Text(t) => {
                    if !p.loose.flow.is_empty() || !t.trim_ascii().is_empty() {
                        text(t, st, &mut p.loose.flow);
                    }
                }
                Node::El(e) => {
                    if let Some(s) = self.style(e, st, above) {
                        self.part(e, s, st, above, p, group);
                    }
                }
            }
        }
        p.close(st, group);
    }

    fn part<'e>(&mut self, e: &'e El, s: Styled, st: &St, above: &mut Vec<&'e El>, p: &mut Parts, group: usize) {
        self.remote(&s.b);
        match s.display {
            Display::Group(g) => {
                p.close(st, group);
                let from = p.rows[g].len();
                above.push(e);
                self.parts(e, &s.st, above, p, g);
                above.pop();
                for r in &mut p.rows[g][from..] {
                    r.st.bg = r.st.bg.or(s.b.bg);
                }
            }
            Display::Row => {
                p.close(st, group);
                let mut c = Cells::default();
                above.push(e);
                for k in &e.kids {
                    match k {
                        Node::Text(t) => {
                            if !c.flow.is_empty() || !t.trim_ascii().is_empty() {
                                text(t, &s.st, &mut c.flow);
                            }
                        }
                        Node::El(k) => {
                            let Some(ks) = self.style(k, &s.st, above) else { continue };
                            if ks.display == Display::Cell {
                                c.close(&s.st);
                                let cell = self.cell(k, ks, above);
                                c.cells.push(cell);
                            } else {
                                self.styled(k, ks, &s.st, above, &mut c.blocks, &mut c.flow);
                            }
                        }
                    }
                }
                above.pop();
                c.close(&s.st);
                p.rows[group].push(Row { st: s.b, cells: c.cells });
            }
            Display::Cell => {
                p.loose.close(st);
                let cell = self.cell(e, s, above);
                p.loose.cells.push(cell);
            }
            Display::Caption => {
                let mut f = vec![];
                let cst = St { align: s.st.align.or(Some(Align::Center)), ..s.st };
                self.children(e, &cst, above, &mut p.caption, &mut f);
                flush(&mut p.caption, &mut f, &cst);
            }
            Display::Col => {
                let n = e.attr("span").and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 60);
                p.cols.extend(std::iter::repeat_n(s.b.width, n));
            }
            _ => self.styled(e, s, st, above, &mut p.loose.blocks, &mut p.loose.flow),
        }
    }

    fn cell<'e>(&mut self, el: &'e El, s: Styled, above: &mut Vec<&'e El>) -> Cell {
        self.remote(&s.b);
        let (mut kids, mut f) = (vec![], vec![]);
        self.children(el, &s.st, above, &mut kids, &mut f);
        flush(&mut kids, &mut f, &s.st);
        let span = |k: &str, max: usize| el.attr(k).and_then(|c| c.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, max);
        Cell { st: BoxStyle { margin: ZERO, auto: [false; 4], root: true, max_h: None, ..s.b }, kids, colspan: span("colspan", 60), rowspan: span("rowspan", 200) }
    }

    // -------------------------------------------------------------- rows of boxes, grids

    /// The children of a row of boxes: every element is a box, and so is the text between them.
    fn flex_parts<'e>(&mut self, el: &'e El, st: &St, above: &mut Vec<&'e El>) -> Vec<Part> {
        let mut out = vec![];
        above.push(el);
        for k in &el.kids {
            let (mut kids, mut f) = (vec![], vec![]);
            let (mut grow, mut shrink, mut basis, mut align) = (0.0, 1.0, None, None);
            match k {
                Node::Text(t) => {
                    if !t.trim_ascii().is_empty() {
                        text(t, st, &mut f);
                    }
                }
                Node::El(e) => {
                    let Some(mut s) = self.style(e, st, above) else { continue };
                    s.display = s.display.alone();
                    let em = s.st.fmt.size;
                    if let Some(v) = find(&s.decls, "flex") {
                        let t = tokens(v);
                        let n: Vec<f32> = t.iter().filter_map(|t| t.parse().ok()).collect();
                        match (v, &n[..]) {
                            ("none", _) => shrink = 0.0,
                            ("auto", _) => grow = 1.0,
                            (_, []) => {}
                            (_, n) => (grow, shrink, basis) = (n[0], *n.get(1).unwrap_or(&1.0), Some(Len::ZERO)),
                        }
                        if let Some(b) = t.iter().filter(|t| t.parse::<f32>().is_err()).find_map(|t| parse_len(t, em)) {
                            basis = Some(b);
                        } else if t.contains(&"auto") {
                            basis = None;
                        }
                    }
                    let own = |k: &str| find(&s.decls, k).and_then(|v| v.parse::<f32>().ok());
                    (grow, shrink) = (own("flex-grow").unwrap_or(grow), own("flex-shrink").unwrap_or(shrink));
                    basis = find(&s.decls, "flex-basis").and_then(|v| parse_len(v, em)).or(basis);
                    align = find(&s.decls, "align-self").and_then(across);
                    self.styled(e, s, st, above, &mut kids, &mut f);
                }
            }
            flush(&mut kids, &mut f, st);
            let block = match kids.len() {
                0 if matches!(k, Node::Text(_)) => continue,
                1 if matches!(kids[0], Block::Box { .. } | Block::Table(_) | Block::Flex(_)) => kids.remove(0),
                _ => Block::Box { st: BoxStyle { root: true, rtl: st.rtl == Some(true), ..Default::default() }, kids },
            };
            out.push(Part { block, grow, shrink, basis, align });
        }
        above.pop();
        // (`align-items` counts for those that say nothing themselves)
        let all = find(&self.decls(el, above), "align-items").and_then(across);
        for p in &mut out {
            p.align = p.align.or(all);
        }
        out
    }

    /// How many columns each child of a grid takes.
    fn spans<'e>(&mut self, el: &'e El, st: &St, above: &mut Vec<&'e El>) -> Vec<usize> {
        above.push(el);
        let out = el
            .kids
            .iter()
            .filter_map(|k| match k {
                Node::Text(t) => (!t.trim_ascii().is_empty()).then_some(1),
                Node::El(e) => {
                    let s = self.style(e, st, above)?;
                    let v = find(&s.decls, "grid-column").unwrap_or("").replace('/', " / ");
                    let n: Vec<i32> = tokens(&v).iter().filter_map(|t| t.parse().ok()).collect();
                    Some(match n[..] {
                        [_, -1] => usize::MAX,
                        [a, b] if b > a => (b - a) as usize,
                        [n] if v.contains("span") => n.max(1) as usize,
                        _ => 1,
                    })
                }
            })
            .collect();
        above.pop();
        out
    }

    // -------------------------------------------------------------- pictures

    fn img(&mut self, el: &El, s: Styled, parent: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let Styled { mut st, mut b, display, decls } = s;
        let mut src = el.attr("src").unwrap_or("").trim().to_string();
        if src.is_empty() {
            return;
        }
        let mut h = (b.height > 0.0).then_some(b.height);
        // tracking pixels: they aren't asked for, but they take the room they have
        let none = |k: &str| find(&decls, k).or(el.attr(k)).is_some_and(|v| matches!(parse_len(v, 14.0), Some(Len::Px(p)) if p == 0.0));
        let thin = matches!(b.width, Some(Len::Px(x)) if x <= 1.0);
        let pixel = none("width") || none("height") || thin && h.is_none_or(|h| h <= 3.0) || h.is_some_and(|h| h <= 1.0) && !matches!(b.width, Some(Len::Pct(_)));
        if pixel {
            (src, st.link) = (String::new(), None);
            b.width = Some(if none("width") { Len::ZERO } else { b.width.unwrap_or(Len::Px(1.0)) });
            h = Some(if none("height") { 0.0 } else { h.unwrap_or(1.0) });
        }
        self.remote_images |= src.starts_with("http");
        let max_h = find(&decls, "max-height").and_then(|v| px(v, st.fmt.size));
        let fit = match find(&decls, "object-fit") {
            Some("cover") => Fit::Cover,
            Some("contain" | "scale-down") => Fit::Contain,
            _ => Fit::Fill,
        };
        // (`height: auto` beats the attribute)
        let h = if find(&decls, "height").is_some_and(|v| v.eq_ignore_ascii_case("auto")) { None } else { h };
        let mut img = Img { src, w: b.width, h, max_w: b.max_w, min_w: b.min_w, max_h, link: st.link.clone(), alt: el.attr("alt").filter(|_| !pixel).unwrap_or("").trim().to_string(), valign: b.valign, radius: b.radius, fit, fmt: st.fmt.clone(), near: parent.fmt.clone() };
        (b.width, b.max_w, b.min_w, b.height, b.max_h, b.clip) = (None, None, None, 0.0, None, false);
        // (inside a frame it's less round)
        let by = |i: usize| b.border[i].w + b.pad[i].px();
        let less = |l: Len, i: usize| match l {
            // (of the frame's size, that is)
            Len::Pct(p) => Len::Sum((by(i) + by((i + 2) % 4)) * p / 100.0 - by(i), p),
            l => Len::Px((l.px() - by(i)).max(0.0)),
        };
        img.radius = [(0, 3, 0), (1, 1, 0), (2, 1, 2), (3, 3, 2)].map(|(k, x, y)| [less(b.radius[k][0], x), less(b.radius[k][1], y)]);
        let blocky = display != Display::Inline && display != Display::InlineBlock;
        if b.trivial() && !blocky {
            flow.push(Inline::Image(Box::new(img)));
            return;
        }
        // with room or a frame around it, a share of the width is the frame's
        if let Some(Len::Pct(_) | Len::Sum(..)) = img.w {
            (b.width, b.border_box) = (img.w.take(), false);
            img.w = Some(Len::Pct(100.0));
        }
        // a block picture is alone on its line, without room for letters under it
        let align = if b.auto[1] && b.auto[3] { Align::Center } else if b.auto[3] { Align::Max } else { b.place };
        let strut = Fmt { size: 0.0, lh: Some(0.0), ..Default::default() };
        img.near = strut.clone();
        let kids = vec![Block::Flow(Flow { items: vec![Inline::Image(Box::new(img))], align: Some(if blocky { align } else { Align::Min }), full: false, rtl: None, strut, indent: Len::ZERO, cut: false, pic: true })];
        b.root = true;
        if blocky && b.seen() && b.width.is_none() {
            // (its frame is around the picture, not all of the line)
            b.shrink = true;
        } else if blocky && b.width.is_none() {
            b.auto = [false; 4];
        }
        place(Block::Box { st: b, kids }, !blocky, parent, out, flow);
    }
}

/// `align-items`. None: they're all as high as the highest.
fn across(v: &str) -> Option<VAlign> {
    match v {
        "center" => Some(VAlign::Middle),
        "flex-start" | "start" => Some(VAlign::Top),
        "flex-end" | "end" => Some(VAlign::Bottom),
        "baseline" => Some(VAlign::Baseline),
        _ => None,
    }
}

/// `grid-template-columns`: what every column's width is.
fn columns(v: &str, gap: f32, em: f32) -> Vec<Option<Len>> {
    enum Col {
        Is(Option<Len>),
        Part(f32),
    }
    fn one(v: &str, gap: f32, em: f32, out: &mut Vec<Col>) {
        for t in tokens(v) {
            let inner = t.split_once('(').map(|(f, r)| (f, r.trim_end_matches(')')));
            match inner {
                Some(("repeat", r)) => {
                    let Some((n, what)) = r.split_once(',') else { continue };
                    let mut each = vec![];
                    one(what, gap, em, &mut each);
                    let n = n.trim().parse::<usize>().unwrap_or_else(|_| {
                        // as many as there's room for in a mail of the usual width
                        let least = tokens(what).first().and_then(|t| t.split_once('(')).and_then(|(_, r)| px(r.split(',').next()?, em)).unwrap_or(200.0);
                        ((600.0 + gap) / (least + gap)).floor() as usize
                    });
                    for _ in 0..n.clamp(1, 24) {
                        one(what, gap, em, out);
                    }
                }
                Some(("minmax", r)) => one(r.rsplit(',').next().unwrap_or("auto"), gap, em, out),
                Some(_) => out.push(Col::Is(parse_len(t, em))),
                None => match t.strip_suffix("fr").and_then(|n| n.parse::<f32>().ok()) {
                    Some(n) => out.push(Col::Part(n.max(0.01))),
                    None if t.starts_with('[') => {}
                    None => out.push(Col::Is(parse_len(t, em))),
                },
            }
        }
    }
    let mut c = vec![];
    one(v, gap, em, &mut c);
    let parts: f32 = c.iter().map(|c| if let Col::Part(n) = c { *n } else { 0.0 }).sum();
    let only = c.iter().all(|c| matches!(c, Col::Part(_)));
    let mut out: Vec<Option<Len>> = c
        .iter()
        .map(|c| match c {
            Col::Is(l) => *l,
            // (beside columns of a given width they share what's left)
            Col::Part(n) => only.then_some(Len::Pct(n * 100.0 / parts)),
        })
        .collect();
    if out.is_empty() {
        out.push(None);
    }
    out
}

/// `<hr>`: a box with a frame and nothing in it. One that looks like all of them is drawn to suit
/// the page.
fn rule(b: BoxStyle, parent: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
    flush(out, flow, parent);
    let plain = b.border == groove(GROOVE.map(Some)) && !b.back.iter().any(|_| true) && b.bg.is_none() && b.height == 0.0 && b.width.is_none() && b.max_w.is_none() && b.auto[1] && b.auto[3] && b.pad == ZERO;
    out.push(match b.margin {
        [Len::Px(m), _, Len::Px(n), _] if plain && m == n => Block::Rule(m),
        _ => Block::Box { st: b, kids: vec![] },
    });
}

/// The frame of an `<hr>`: lit from below.
const GROOVE: [Color32; 4] = [Color32::from_gray(0x9a), Color32::from_gray(0xee), Color32::from_gray(0xee), Color32::from_gray(0x9a)];

fn groove(c: [Option<Color32>; 4]) -> [Edge; 4] {
    c.map(|c| Edge { w: 1.0, color: c.unwrap_or_default(), dash: Dash::Solid })
}

/// Ends a table that was made for rows or cells without one.
fn close(p: &mut Parts, st: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
    if !p.empty() {
        flush(out, flow, st);
        let p = std::mem::take(p);
        let place = st.place.unwrap_or(if st.rtl == Some(true) { Align::Max } else { Align::Min });
        out.append(&mut p.table(st, BoxStyle { place, rtl: st.rtl == Some(true), border_box: true, ..Default::default() }, false));
    }
}

fn set_line(st: &mut St, v: &str) {
    let v = v.trim();
    if v.eq_ignore_ascii_case("normal") {
        st.line = Line::Normal;
    } else if let Ok(k) = v.parse::<f32>() {
        st.line = Line::Times(k.clamp(0.0, 10.0));
    } else if let Some(l) = parse_len(v, st.fmt.size) {
        st.line = Line::Px(l.of(st.fmt.size).clamp(0.0, 600.0));
    }
}

/// Adds text to the paragraph being built.
fn text(t: &str, st: &St, flow: &mut Vec<Inline>) {
    if st.white == White::Normal {
        words(collapse(t), st, flow);
        return;
    }
    let t = t.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = vec![];
    for (i, line) in t.split('\n').enumerate() {
        lines.push((i > 0, if st.white == White::Line { collapse(line) } else { unseen(&line.replace('\t', "        ")) }));
    }
    for (new, line) in lines {
        if new {
            flow.push(Inline::Break);
        }
        words(line, st, flow);
    }
}

/// Words the way they're to be written, with links where addresses are.
fn words(t: String, st: &St, flow: &mut Vec<Inline>) {
    let t = match st.case {
        1 => t.to_uppercase(),
        2 => t.to_lowercase(),
        3 => {
            let mut start = true;
            let mut out = String::new();
            for c in t.chars() {
                if start { out.extend(c.to_uppercase()) } else { out.push(c) }
                start = c.is_whitespace();
            }
            out
        }
        _ => t,
    };
    let first = flow.len();
    match &st.link {
        _ if t.is_empty() => {}
        None if !st.anchor => linkify(&t, &st.fmt, flow),
        link => flow.push(Inline::Text { text: t, fmt: st.fmt.clone(), link: link.clone() }),
    }
    if !st.caps {
        return;
    }
    // small letters as little capitals
    for i in flow.split_off(first) {
        let Inline::Text { text, fmt, link } = i else { continue };
        let small = Fmt { small: true, ..fmt.clone() };
        let mut rest = text.as_str();
        while let Some(low) = rest.chars().next().map(char::is_lowercase) {
            let (part, more) = rest.split_at(rest.find(|c: char| c.is_lowercase() != low).unwrap_or(rest.len()));
            flow.push(Inline::Text { text: if low { part.to_uppercase() } else { part.to_string() }, fmt: if low { small.clone() } else { fmt.clone() }, link: link.clone() });
            rest = more;
        }
    }
}

/// Without the signs that mean nothing in the middle of a text.
fn unseen(t: &str) -> String {
    t.chars().filter(|c| !matches!(c, '\u{feff}' | '\u{34f}')).collect()
}

fn collapse(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut space = false;
    for c in t.chars() {
        match c {
            ' ' | '\n' | '\r' | '\t' | '\u{c}' => space = true,
            '\u{feff}' | '\u{34f}' => {}
            c => {
                if space {
                    out.push(' ');
                    space = false;
                }
                out.push(c);
            }
        }
    }
    if space {
        out.push(' ');
    }
    out
}

/// Ends the current paragraph.
fn flush(out: &mut Vec<Block>, flow: &mut Vec<Inline>, st: &St) {
    let mut items = std::mem::take(flow);
    let st = st.block.as_deref().unwrap_or(st);
    // words with a frame that a box comes in between of go on below it
    let mut open = vec![];
    for (i, it) in items.iter().enumerate() {
        match it {
            Inline::Open(..) => open.push(i),
            Inline::Close => _ = open.pop(),
            _ => {}
        }
    }
    for i in &open {
        if let Inline::Open(b, f) = &mut items[*i] {
            let (start, end) = if b.rtl { (1, 3) } else { (3, 1) };
            flow.push(Inline::Open(Box::new((**b).clone().open_at(start)), f.clone()));
            **b = (**b).clone().open_at(end);
        }
    }
    items.extend(open.iter().map(|_| Inline::Close));
    if st.white != White::Pre {
        // one space between words, also where it is split over elements, and none at line ends
        let mut space = true;
        for i in &mut items {
            match i {
                Inline::Text { text, .. } => {
                    if space && text.starts_with(' ') {
                        text.remove(0);
                    }
                    if !text.is_empty() {
                        space = text.ends_with(' ');
                    }
                }
                Inline::Break => space = true,
                Inline::Open(..) | Inline::Close => {}
                _ => space = false,
            }
        }
        let mut end = true;
        for i in items.iter_mut().rev() {
            match i {
                Inline::Text { text, .. } => {
                    if end && text.ends_with(' ') {
                        text.pop();
                    }
                    end &= text.is_empty();
                }
                Inline::Break => end = true,
                Inline::Open(..) | Inline::Close => {}
                _ => end = false,
            }
        }
        items.retain(|i| !matches!(i, Inline::Text { text, .. } if text.is_empty()));
    }
    // (nothing but a frame is a line only when that takes room)
    if items.iter().all(|i| match i {
        Inline::Open(b, _) => !b.edged(),
        i => matches!(i, Inline::Close),
    }) {
        return;
    }
    // Hebrew without a declared direction reads from the right; inside a layout table it stays
    // on the side the table puts it
    let align = st.align.or((st.in_table && st.rtl.is_none()).then_some(Align::Min));
    out.push(Block::Flow(Flow { items, align, full: st.full, rtl: st.rtl, strut: st.fmt.clone(), indent: st.indent, cut: st.cut && st.nowrap, pic: false }));
}

/// A plain-text body: paragraphs, clickable links, and quoted ("> ") lines, hidden as `quotes` says.
pub fn plain(text: &str, quotes: Option<Sort>) -> Vec<Block> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(r) = quotes.and_then(|sort| crate::folds::lines(&lines, sort)) else { return plain_lines(&lines) };
    let mut out = plain_lines(&lines[..r.start]);
    out.push(Block::Quote { more: false, kids: plain_lines(&lines[r.clone()]) });
    let under = plain_lines(&lines[r.end..]);
    if !under.is_empty() {
        out.push(Block::Space(SMALL * LINE));
        out.extend(under);
    }
    out
}

fn plain_lines(lines: &[&str]) -> Vec<Block> {
    let mut out = vec![];
    let mut para: Vec<&str> = vec![];
    let mut quoted: Vec<String> = vec![];
    let flush_para = |out: &mut Vec<Block>, para: &mut Vec<&str>| {
        if para.is_empty() {
            return;
        }
        let mut items = vec![];
        for (i, l) in para.iter().enumerate() {
            if i > 0 {
                items.push(Inline::Break);
            }
            linkify(&unseen(&l.replace('\t', "        ").replace('\r', "")), &Fmt::default(), &mut items);
        }
        // each line in the direction of its own first letter
        out.push(Block::Flow(Flow { items, align: None, full: false, rtl: None, strut: Fmt::default(), indent: Len::ZERO, cut: false, pic: false }));
        out.push(Block::Space(SMALL * LINE));
        para.clear();
    };
    let flush_quote = |out: &mut Vec<Block>, quoted: &mut Vec<String>| {
        if quoted.is_empty() {
            return;
        }
        let inner: Vec<String> = quoted.drain(..).collect();
        let refs: Vec<&str> = inner.iter().map(|s| s.as_str()).collect();
        let kids = plain_lines(&refs);
        // the bar goes on the side the text starts on
        let rtl = crate::bidi::starts_rtl(&inner.join(" "));
        let side = if rtl { 1 } else { 3 };
        let mut st = BoxStyle { margin: [Len::Px(2.0), Len::ZERO, Len::Px(6.0), Len::ZERO], rtl, ..Default::default() };
        st.pad[side] = Len::Px(12.0);
        st.border[side] = Edge { w: 1.0, color: Color32::from_gray(0xcc), dash: Dash::Solid };
        out.push(Block::Box { st, kids });
    };
    for l in lines {
        if let Some(q) = l.strip_prefix('>') {
            flush_para(&mut out, &mut para);
            quoted.push(q.strip_prefix(' ').unwrap_or(q).to_string());
            continue;
        }
        flush_quote(&mut out, &mut quoted);
        if l.trim().is_empty() {
            flush_para(&mut out, &mut para);
        } else {
            para.push(l);
        }
    }
    flush_para(&mut out, &mut para);
    flush_quote(&mut out, &mut quoted);
    while matches!(out.last(), Some(Block::Space(_))) {
        out.pop();
    }
    out
}

/// Gmail's color for a link that has none of its own.
pub const LINK: Color32 = Color32::from_rgb(0x11, 0x55, 0xcc);

/// Adds a text, with links where a web or mail address is written out in it.
fn linkify(s: &str, fmt: &Fmt, out: &mut Vec<Inline>) {
    let mut last = 0;
    for (r, to) in crate::weblinks::find(s) {
        if last < r.start {
            out.push(Inline::Text { text: s[last..r.start].to_string(), fmt: fmt.clone(), link: None });
        }
        let lf = Fmt { color: Some(LINK), line_color: Some(LINK), underline: true, ..fmt.clone() };
        last = r.end;
        out.push(Inline::Text { text: s[r].to_string(), fmt: lf, link: Some(to) });
    }
    if last < s.len() {
        out.push(Inline::Text { text: s[last..].to_string(), fmt: fmt.clone(), link: None });
    }
}

/// Whole-message text, for searching or copying.
pub fn plain_text_of(blocks: &[Block]) -> String {
    let mut s = String::new();
    for b in blocks {
        match b {
            Block::Flow(f) => {
                for i in &f.items {
                    match i {
                        Inline::Text { text, .. } => s.push_str(text),
                        Inline::Break => s.push('\n'),
                        Inline::Object(b) => s.push_str(plain_text_of(std::slice::from_ref(b)).trim_end()),
                        _ => {}
                    }
                }
                if !matches!(f.items.last(), Some(Inline::Break)) {
                    s.push('\n');
                }
            }
            Block::Box { kids, .. } | Block::Quote { kids, .. } => s.push_str(&plain_text_of(kids)),
            Block::Table(t) => {
                for r in &t.rows {
                    for c in &r.cells {
                        s.push_str(&plain_text_of(&c.kids));
                    }
                }
            }
            Block::Flex(f) => f.parts.iter().for_each(|p| s.push_str(&plain_text_of(std::slice::from_ref(&p.block)))),
            _ => {}
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(h: &str) -> Vec<Block> {
        let d = crate::html::parse(h);
        Compiler::new(&d.css, Some(Sort::Answer)).compile(&d.root)
    }

    #[test]
    fn quotes() {
        // one fold for the whole history, and what's written under it is to be seen
        let b = go("<div>Hi</div><div class=gmail_quote>On Mon:<blockquote class=gmail_quote>old</blockquote></div>my answer");
        let [Block::Box { .. } | Block::Flow(_), Block::Quote { kids, more: false }, Block::Flow(_)] = &b[..] else { panic!("{} blocks", b.len()) };
        fn nested(b: &[Block]) -> bool {
            b.iter().any(|b| match b {
                Block::Quote { .. } => true,
                Block::Box { kids, .. } => nested(kids),
                _ => false,
            })
        }
        assert!(!nested(kids));
        let all = plain_text_of(&b);
        assert!(["Hi", "On Mon:", "old", "my answer"].iter().all(|s| all.contains(s)), "{all}");
        // what's only written out is a link as well, and one that is one stays what it is
        let b = go("<p>See example.com/a or <a href=\"https://x.com/go\">www.y.com</a>, <b>dana@x.com</b></p>");
        let mut links = vec![];
        fn go_on(b: &[Block], out: &mut Vec<(String, String)>) {
            for b in b {
                match b {
                    Block::Flow(f) => out.extend(f.items.iter().filter_map(|i| if let Inline::Text { text, link: Some(l), .. } = i { Some((text.clone(), l.clone())) } else { None })),
                    Block::Box { kids, .. } | Block::Quote { kids, .. } => go_on(kids, out),
                    _ => {}
                }
            }
        }
        go_on(&b, &mut links);
        assert_eq!(links, [("example.com/a", "http://example.com/a"), ("www.y.com", "https://x.com/go"), ("dana@x.com", "mailto:dana@x.com")].map(|(a, b)| (a.to_string(), b.to_string())));
        // an empty one doesn't hide the mail
        let b = go("<div class=gmail_quote></div><p>the mail</p>");
        assert!(!nested(&b) && plain_text_of(&b).contains("the mail"));
    }

    /// The looks of the first text with `word` in it.
    fn look(h: &str, word: &str) -> Fmt {
        fn find(b: &[Block], word: &str) -> Option<Fmt> {
            b.iter().find_map(|b| match b {
                Block::Flow(f) => f.items.iter().find_map(|i| match i {
                    Inline::Text { text, fmt, .. } if text.contains(word) => Some(fmt.clone()),
                    Inline::Object(b) => find(std::slice::from_ref(b), word),
                    _ => None,
                }),
                Block::Box { kids, .. } | Block::Quote { kids, .. } => find(kids, word),
                Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).find_map(|c| find(&c.kids, word)),
                Block::Flex(f) => f.parts.iter().find_map(|p| find(std::slice::from_ref(&p.block), word)),
                _ => None,
            })
        }
        find(&go(h), word).unwrap_or_else(|| panic!("no {word} in {h}"))
    }

    #[test]
    fn the_looks_of_words() {
        for (h, w) in [("<b>x", 700), ("<b><strong>x", 900), ("<h2>x", 700), ("<h2><b>x", 900), ("<b><span style='font-weight:normal'>x", 400), ("<span style='font-weight:300'><b>x", 400), ("<p style='font:bold 12px Arial'>x", 700), ("<b><p style='font:12px Arial'>x", 400)] {
            assert_eq!(look(h, "x").weight, w, "{h}");
        }
        let f = look("<p style=\"font: italic 14px/20px Georgia, serif\">x", "x");
        assert_eq!((f.size, f.lh, f.italic, f.family), (14.0, Some(20.0), true, crate::fonts::find("georgia")));
        assert_eq!(look("<p style=\"font: 14px / 2 Arial\">x", "x").lh, Some(28.0));
        assert_eq!((look("<p style='line-height:normal'>x", "x").lh, look("<p style='line-height:150%;font-size:20px'>x", "x").lh), (None, Some(30.0)));
        // a line under words goes on in what's inside, in the color it began with …
        let f = look("<a href=y style='color:red'><span style='color:blue;text-decoration:none'>x</span></a>", "x");
        assert!(f.underline && f.color == Some(Color32::BLUE) && f.line_color == Some(Color32::RED));
        // … but a link may do without, and a box of its own has none
        assert!(!look("<a href=y style='text-decoration:none'>x</a>", "x").underline);
        assert!(!look("<a href=y><span style='display:inline-block'>x</span></a>", "x").underline);
        // small raised letters, and how much of them is to be seen
        let f = look("<span style='opacity:.5'>a<sup style='opacity:.5'>x</sup></span>", "x");
        assert!(f.raise > 3.0 && f.fade == 0.25 && f.size < 11.0);
        assert!(look("a<sub>x</sub>", "x").raise < 0.0);
        // variables have no value here, only what stands in for it
        assert_eq!(look("<p style='color:var(--a, var(--b, red));font-size:var(--c)'>x", "x"), Fmt { color: Some(Color32::RED), ..Default::default() });
        // where words may be cut
        for (h, w) in [("<td nowrap>x", Wrap::Words), ("<table><td nowrap>x", Wrap::Never), ("<p style='word-break:break-word'>x", Wrap::Loose), ("<p style='word-break:break-all'>x", Wrap::Letters), ("<p style='white-space:nowrap'><span style='white-space:normal'>x", Wrap::Words)] {
            assert_eq!(look(h, "x").wrap, w, "{h}");
        }
    }

    /// All text of a mail in one line, with (what's a link).
    fn words(h: &str) -> String {
        fn all(b: &[Block], out: &mut String) {
            for b in b {
                match b {
                    Block::Flow(f) => f.items.iter().for_each(|i| match i {
                        Inline::Text { text, link: Some(l), .. } => *out += &format!("({text}>{l})"),
                        Inline::Text { text, .. } => *out += text,
                        Inline::Image(i) => *out += &format!("[{}|{}|{}]", i.src, i.alt, i.link.as_deref().unwrap_or("")),
                        Inline::Object(b) => all(std::slice::from_ref(b), out),
                        Inline::Break => *out += "/",
                        _ => {}
                    }),
                    Block::Box { kids, .. } | Block::Quote { kids, .. } => all(kids, out),
                    _ => {}
                }
            }
        }
        let mut out = String::new();
        all(&go(h), &mut out);
        out
    }

    #[test]
    fn small_things_in_a_text() {
        for (h, t) in [
            ("a <q>b <q>c</q></q>", "a “b ‘c’”"),
            ("<p style='text-transform:uppercase'>one <i style='text-transform:none'>two</i></p>", "ONE two"),
            ("<pre style='text-transform:uppercase'>a  b</pre>", "A  B"),
            ("<span style='text-transform:capitalize'>one two</span>", "One Two"),
            ("<pre>see example.com/a now</pre>", "see (example.com/a>http://example.com/a) now"),
            // an <a> that goes nowhere stays without a link, whatever is written in it
            ("<a name=x>example.com/a</a>", "example.com/a"),
            ("<a href=\"https://x.com\">y.com and z.com</a>", "(y.com and z.com>https://x.com)"),
        ] {
            assert_eq!(words(h), t, "{h}");
        }
        // what an abbreviation is short for is dotted under it; a mark is black on yellow
        let f = look("<abbr title='for example'>x</abbr>", "x");
        assert!(f.underline && f.line == Dash::Dotted);
        assert!(!look("<abbr>x</abbr>", "x").underline);
        assert_eq!(look("<mark>x</mark>", "x").color, Some(Color32::BLACK));
        assert!(look("<p style='font-variant:small-caps'>x", "X").small && !look("<p>x", "x").small);
    }

    /// What only counts readers isn't asked for, says nothing and goes nowhere; a picture that's
    /// just small is one.
    #[test]
    fn pixels_that_count_readers() {
        for h in ["width=1 height=1", "width=0 height=0", "style='width:1px;height:1px'", "style='width:1px !important' height=1", "width=1", "height=0 width=600", "height=1"] {
            assert_eq!(words(&format!("<a href=\"https://x.com/go\"><img src=\"https://x.com/open.gif\" alt=\"seen\" {h}></a>")), "[||]", "{h}");
        }
        for h in ["width=20 height=20", "", "width=1 height=40", "width='100%' height=1"] {
            assert_eq!(words(&format!("<a href=\"https://x.com/go\"><img src=\"https://x.com/line.gif\" alt=\"seen\" {h}></a>")), "[https://x.com/line.gif|seen|https://x.com/go]", "{h}");
        }
        for h in ["<img src=\"https://x.com/a.gif\" style='display:none'>", "<img alt=x>", "<img src=''>"] {
            assert_eq!(words(h), "", "{h}");
        }
    }

    /// Tables of any kind as `rows of cells`: `a,b|c`.
    fn tables(h: &str) -> Vec<String> {
        fn all(b: &[Block], out: &mut Vec<String>) {
            for b in b {
                match b {
                    Block::Table(t) => {
                        out.push(t.rows.iter().map(|r| r.cells.iter().map(|c| plain_text_of(&c.kids).trim().replace('\n', "/")).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("|"));
                        t.rows.iter().flat_map(|r| &r.cells).for_each(|c| all(&c.kids, out));
                    }
                    Block::Box { kids, .. } | Block::Quote { kids, .. } => all(kids, out),
                    Block::Flow(f) => f.items.iter().for_each(|i| if let Inline::Object(b) = i { all(std::slice::from_ref(b), out) }),
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        all(&go(h), &mut out);
        out
    }

    #[test]
    fn tables_of_any_element() {
        for (h, t) in [
            ("<table><tr><td>a<td>b<tr><td>c</table>", vec!["a,b|c"]),
            // the foot is below the body, wherever it's written
            ("<table><tfoot><tr><td>z</tfoot><tr><td>a<thead><tr><th>h</table>", vec!["h|a|z"]),
            ("<div style='display:table'><div style='display:table-row'><div style='display:table-cell'>a</div> <div style='display:table-cell'>b</div></div></div>", vec!["a,b"]),
            // rows and tables that are missing are made up
            ("<div style='display:table'><i style='display:table-cell'>a</i><i style='display:table-cell'>b</i></div>", vec!["a,b"]),
            ("x<div style='display:table-cell'>a</div> <div style='display:table-cell'>b</div>y", vec!["a,b"]),
            ("<div style='display:table'>a <b>b</b><div>c</div></div>", vec!["a b/c"]),
            // cells turned into blocks stand on top of each other
            ("<table><tr><td style='display:block'>a</td><td style='display:block'>b</td></tr></table>", vec!["a/b"]),
            ("<table><tr><td style='display:none'>a</td><td>b</td></tr></table>", vec!["b"]),
            ("<table style='display:block'><tr><td>a<td>b</table>", vec!["a,b"]),
            ("<div style='display:grid;grid-template-columns:repeat(2, 1fr) 20px'><p>a</p>b<p>c</p><p style='grid-column:span 2'>d</p><p>e</p></div>", vec!["a,b,c|d,e"]),
        ] {
            assert_eq!(tables(h), t, "{h}");
        }
        assert!(tables("<div style='display:table;width:100px'></div>").is_empty());
        assert_eq!(columns("100px minmax(10px, 1fr) auto", 0.0, 16.0), [Some(Len::Px(100.0)), None, None]);
        assert_eq!(columns("1fr 3fr", 0.0, 16.0), [Some(Len::Pct(25.0)), Some(Len::Pct(75.0))]);
        assert_eq!(columns("repeat(auto-fit, minmax(180px, 1fr))", 20.0, 16.0).len(), 3);
    }

    #[test]
    fn cells_share_their_lines() {
        // the room lines take in every cell (top, right, bottom, left) and around the table, and
        // the lines: before which row or column, from where to where, how wide
        let of = |h: &str| {
            let b = go(h);
            let Block::Table(t) = &b[0] else { panic!() };
            assert_eq!(t.gap, [0.0; 2]);
            let cells: Vec<[f32; 4]> = t.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.st.border.map(|e| e.w))).collect();
            let lines = |l: &[Run]| l.iter().map(|r| format!("{}:{}-{} {}", r.at, r.from, r.to, r.edge.w)).collect::<Vec<_>>().join(", ");
            (cells, t.st.border.map(|e| e.w), lines(&t.lines.across), lines(&t.lines.down))
        };
        // one line between two cells, half in each; the table's own around them
        let td = "<td style='border:1px solid red'>";
        let (cells, table, across, down) = of(&format!("<table style='border-collapse:collapse;border:2px solid'><tr>{td}a{td}b<tr>{td}c{td}d</table>"));
        assert_eq!(cells, [[1.0, 0.5, 0.5, 1.0], [1.0, 1.0, 0.5, 0.5], [0.5, 0.5, 1.0, 1.0], [0.5, 1.0, 1.0, 0.5]]);
        assert_eq!((table, across.as_str(), down.as_str()), ([1.0; 4], "0:0-2 2, 1:0-2 1, 2:0-2 2", "0:0-2 2, 1:0-2 1, 2:0-2 2"));
        // a row's line under all its cells; the wider of two counts
        let (cells, table, across, down) = of("<table style='border-collapse:collapse'><tr style='border-bottom:1px solid'><td>a<td>b<tr><td style='border-top:3px solid'>c<td>d</table>");
        assert_eq!(cells, [[0.0, 0.0, 1.5, 0.0], [0.0, 0.0, 0.5, 0.0], [1.5, 0.0, 0.0, 0.0], [0.5, 0.0, 0.0, 0.0]]);
        assert_eq!((table, across.as_str(), down.as_str()), ([0.0; 4], "1:0-1 3, 1:1-2 1", ""));
        // `border=1`; lines don't go through a cell that reaches over them
        let (cells, table, across, down) = of("<table border=1 style='border-collapse:collapse'><tr><td colspan=2>a<tr><td>b<td>c</table>");
        assert_eq!((cells, table), (vec![[0.5; 4]; 3], [0.5; 4]));
        assert_eq!((across.as_str(), down.as_str()), ("0:0-2 1, 1:0-2 1, 2:0-2 1", "0:0-2 1, 1:1-2 1, 2:0-2 1"));
        // of two as wide, the one that shows more: double, solid, dashed, dotted
        let two = |a: &str, b: &str| {
            let b = go(&format!("<table style='border-collapse:collapse'><tr><td style='border-right:3px {a}'>a<td style='border-left:3px {b}'>b</table>"));
            let Block::Table(t) = &b[0] else { panic!() };
            (t.lines.down[0].edge.dash, t.lines.down[0].edge.color)
        };
        assert_eq!((two("dotted red", "solid lime").0, two("solid red", "double lime").0, two("solid red", "dashed lime").0), (Dash::Solid, Dash::Double, Dash::Solid));
        assert_eq!((two("solid red", "solid lime").1, two("solid lime", "solid red").1), (Color32::RED, Color32::GREEN));
    }

    #[test]
    fn lists_count() {
        fn marks(b: &[Block], out: &mut Vec<Mark>) {
            for b in b {
                if let Block::Box { st, kids } = b {
                    out.extend(st.marker.as_ref().map(|m| m.0.clone()));
                    marks(kids, out);
                }
            }
        }
        let of = |h: &str| {
            let mut m = vec![];
            marks(&go(h), &mut m);
            m.iter().map(|m| if let Mark::Text(t) = m { t.clone() } else { format!("{m:?}") }).collect::<Vec<_>>().join(" ")
        };
        for (h, m) in [
            ("<ul><li>a<ul><li>b<ul><li>c</ul></ul><li>d</ul>", "Disc Circle Square Disc"),
            ("<ol start=3><li>a<li value=7>b<li>c<ol type=a><li>d<li>e</ol><li>f</ol>", "3. 7. 8. a. b. 9."),
            ("<ol type=I><li>a<li>b<li>c<li>d</ol>", "I. II. III. IV."),
            ("<ul style='list-style:none'><li>a<li style='list-style-type:square'>b</ul>", "Square"),
            ("<ul><li style='list-style-position:inside'>a</ul>", ""),
        ] {
            assert_eq!(of(h), m, "{h}");
        }
        assert_eq!((mark(List::Letter(false), 28), mark(List::Roman(true), 1994)), (Some(Mark::Text("ab.".into())), Some(Mark::Text("MCMXCIV.".into()))));
    }
}
