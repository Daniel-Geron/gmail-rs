//! Turns a mail's HTML into a small tree of blocks with their styles worked out (the CSS
//! cascade, old-style HTML attributes, direction, quoted text). `layout` places and draws it.

use crate::html::{Decl, El, Node, Rule};
use egui::{Align, Color32};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Px(f32),
    Pct(f32),
}

impl Len {
    /// Pixels, when what a percentage is of isn't known.
    pub fn px(self) -> f32 {
        if let Len::Px(p) = self { p } else { 0.0 }
    }
    pub fn of(self, avail: f32) -> f32 {
        match self {
            Len::Px(p) => p,
            Len::Pct(p) => avail * p / 100.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fmt {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub mono: bool,
    pub color: Option<Color32>,
    pub bg: Option<Color32>,
    pub sup: bool,
    /// index into `theme::MAIL_FONTS`, or None for the app's own font
    pub family: Option<u8>,
    /// line height in points
    pub lh: f32,
    pub nowrap: bool,
    pub spacing: f32,
}

/// Gmail's line height for mail that doesn't set one.
const LINE: f32 = 1.5;

impl Default for Fmt {
    fn default() -> Self {
        Fmt { size: 14.0, bold: false, italic: false, underline: false, strike: false, mono: false, color: None, bg: None, sup: false, family: None, lh: 14.0 * LINE, nowrap: false, spacing: 0.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Img {
    pub src: String,
    pub w: Option<Len>,
    pub h: Option<f32>,
    pub max_w: Option<Len>,
    pub max_h: Option<f32>,
    pub link: Option<String>,
    pub alt: String,
    pub valign: VAlign,
    pub radius: [f32; 4],
}

#[derive(Clone, Debug)]
pub enum Inline {
    Text { text: String, fmt: Fmt, link: Option<String> },
    Image(Img),
    /// A box in the line: a button, or columns made with `display: inline-block`.
    Object(Block),
    Break,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum VAlign {
    Top,
    Middle,
    Bottom,
    #[default]
    Baseline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// Everything about a box but its contents. Sides are top, right, bottom, left.
#[derive(Clone, Debug)]
pub struct BoxStyle {
    pub bg: Option<Color32>,
    pub pad: [Len; 4],
    pub margin: [Len; 4],
    pub auto: [bool; 4],
    pub border: [(f32, Color32); 4],
    /// top left, top right, bottom right, bottom left
    pub radius: [f32; 4],
    pub width: Option<Len>,
    pub max_w: Option<Len>,
    pub min_w: Option<Len>,
    pub height: f32,
    pub border_box: bool,
    pub float: Option<Side>,
    pub clear: bool,
    /// its contents can't collapse margins with it or run around floats outside it
    pub root: bool,
    /// where it sits in its parent when it is narrower
    pub place: Align,
    /// "•" or "1." next to a list item
    pub marker: Option<(String, Fmt)>,
    pub rtl: bool,
    pub link: Option<String>,
    pub valign: VAlign,
}

const ZERO: [Len; 4] = [Len::Px(0.0); 4];

impl Default for BoxStyle {
    fn default() -> Self {
        BoxStyle { bg: None, pad: ZERO, margin: ZERO, auto: [false; 4], border: [(0.0, Color32::TRANSPARENT); 4], radius: [0.0; 4], width: None, max_w: None, min_w: None, height: 0.0, border_box: false, float: None, clear: false, root: false, place: Align::Min, marker: None, rtl: false, link: None, valign: VAlign::Baseline }
    }
}

impl BoxStyle {
    fn bordered(&self) -> bool {
        self.border.iter().any(|b| b.0 > 0.0)
    }
    /// Nothing to see and nothing that moves the contents.
    fn trivial(&self) -> bool {
        self.bg.is_none() && self.pad == ZERO && self.margin == ZERO && !self.auto.contains(&true) && !self.bordered() && self.width.is_none() && self.max_w.is_none() && self.min_w.is_none() && self.height == 0.0 && self.float.is_none() && !self.clear && self.marker.is_none()
    }
    /// An inline element that looks like a button or a tag.
    fn chip(&self) -> bool {
        self.pad != ZERO && (self.bg.is_some() || self.bordered()) || self.border.iter().all(|b| b.0 > 0.0)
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
    pub cells: Vec<Cell>,
    pub bg: Option<Color32>,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub st: BoxStyle,
    pub rows: Vec<Row>,
    pub spacing: f32,
    /// borders of neighboring cells are one line
    pub collapse: bool,
    /// `table-layout: fixed`
    pub fixed: bool,
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub items: Vec<Inline>,
    /// None: the side its text starts on
    pub align: Option<Align>,
    /// None: from its first letter, line by line
    pub rtl: Option<bool>,
    /// font size and line height of the block it is in
    pub strut: (f32, f32),
}

#[derive(Clone, Debug)]
pub enum Block {
    Flow(Flow),
    Box { st: BoxStyle, kids: Vec<Block> },
    Table(Table),
    Rule,
    /// Earlier messages quoted under a reply: hidden behind "•••" like Gmail does.
    Quote { id: usize, kids: Vec<Block> },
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
}

/// The inherited styles.
#[derive(Clone)]
struct St {
    fmt: Fmt,
    align: Option<Align>,
    /// `<center>` and `align=`: these move boxes too, not just text
    place: Option<Align>,
    link: Option<String>,
    white: White,
    rtl: Option<bool>,
    line: Line,
    in_table: bool,
    /// text-transform: 1 upper, 2 lower, 3 capitalize
    case: u8,
    bullets: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Display {
    Inline,
    Block,
    InlineBlock,
    Flex,
}

/// Splits at spaces, but not inside brackets: `1px solid rgb(1, 2, 3)`.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let (mut start, mut depth) = (0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c.is_whitespace() && depth <= 0 => {
                if start < i {
                    out.push(&s[start..i]);
                }
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

pub fn parse_color(s: &str) -> Option<Color32> {
    let s = s.trim().trim_end_matches(',').to_ascii_lowercase();
    let s = s.as_str();
    let hex = s.strip_prefix('#').or((s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s));
    if let Some(h) = hex {
        if !h.is_ascii() {
            return None;
        }
        let v = |a: &str| u8::from_str_radix(a, 16).ok();
        return match h.len() {
            3 => Some(Color32::from_rgb(v(&h[0..1].repeat(2))?, v(&h[1..2].repeat(2))?, v(&h[2..3].repeat(2))?)),
            6 => Some(Color32::from_rgb(v(&h[0..2])?, v(&h[2..4])?, v(&h[4..6])?)),
            8 => Some(Color32::from_rgba_unmultiplied(v(&h[0..2])?, v(&h[2..4])?, v(&h[4..6])?, v(&h[6..8])?)).filter(|c| c.a() > 8),
            _ => None,
        };
    }
    if s.starts_with("rgb") {
        let inner = s.split_once('(')?.1.trim_end_matches(')');
        let n: Vec<f32> = inner
            .split([',', ' ', '/'])
            .filter(|x| !x.is_empty())
            .enumerate()
            .filter_map(|(i, x)| match x.strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok().map(|v| if i == 3 { v / 100.0 } else { v * 2.55 }),
                None => x.parse().ok(),
            })
            .collect();
        if n.len() < 3 {
            return None;
        }
        let a = n.get(3).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        return (a > 0.03).then(|| Color32::from_rgba_unmultiplied(n[0] as u8, n[1] as u8, n[2] as u8, (a * 255.0) as u8));
    }
    let hex = match s {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "navy" => 0x000080,
        "maroon" => 0x800000,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "olive" => 0x808000,
        "orange" => 0xffa500,
        "yellow" => 0xffff00,
        "lime" => 0x00ff00,
        "aqua" | "cyan" => 0x00ffff,
        "fuchsia" | "magenta" => 0xff00ff,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "whitesmoke" => 0xf5f5f5,
        "gainsboro" => 0xdcdcdc,
        "dimgray" | "dimgrey" => 0x696969,
        "darkblue" => 0x00008b,
        "darkred" => 0x8b0000,
        "darkgreen" => 0x006400,
        "brown" => 0xa52a2a,
        "pink" => 0xffc0cb,
        "gold" => 0xffd700,
        "beige" => 0xf5f5dc,
        "ivory" => 0xfffff0,
        "linen" => 0xfaf0e6,
        "lightblue" => 0xadd8e6,
        "steelblue" => 0x4682b4,
        "royalblue" => 0x4169e1,
        "dodgerblue" => 0x1e90ff,
        "crimson" => 0xdc143c,
        "tomato" => 0xff6347,
        "coral" => 0xff7f50,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "slategray" | "slategrey" => 0x708090,
        "aliceblue" => 0xf0f8ff,
        "ghostwhite" => 0xf8f8ff,
        "snow" => 0xfffafa,
        "transparent" | "none" | "inherit" | "initial" => return None,
        _ => return None,
    };
    Some(Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8))
}

fn parse_len(s: &str, em: f32) -> Option<Len> {
    let s = s.trim().to_ascii_lowercase();
    let n = |p: &str| p.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    if let Some(p) = s.strip_suffix('%') {
        return n(p).map(Len::Pct);
    }
    for (unit, k) in [("px", 1.0), ("pt", 4.0 / 3.0), ("rem", 16.0), ("em", em), ("ex", em * 0.5), ("ch", em * 0.5), ("in", 96.0), ("cm", 37.8), ("mm", 3.78)] {
        if let Some(p) = s.strip_suffix(unit) {
            return n(p).map(|v| Len::Px(v * k));
        }
    }
    n(&s).map(Len::Px)
}

fn px(s: &str, em: f32) -> Option<f32> {
    match parse_len(s, em)? {
        Len::Px(p) => Some(p),
        Len::Pct(_) => None,
    }
}

/// 1 to 4 values -> top, right, bottom, left
fn four<T: Copy>(s: &str, f: impl Fn(&str) -> T) -> Option<[T; 4]> {
    let v: Vec<T> = tokens(s).into_iter().map(f).collect();
    Some(match v.len() {
        0 => return None,
        1 => [v[0]; 4],
        2 => [v[0], v[1], v[0], v[1]],
        3 => [v[0], v[1], v[2], v[1]],
        _ => [v[0], v[1], v[2], v[3]],
    })
}

fn side(name: &str) -> Option<usize> {
    ["top", "right", "bottom", "left"].iter().position(|s| *s == name)
}

fn font_size(v: &str, parent: f32) -> Option<f32> {
    let k = match v.trim() {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "smaller" => parent * 0.83,
        "larger" => parent * 1.2,
        _ => parse_len(v, parent)?.of(parent),
    };
    Some(k.clamp(0.0, 80.0))
}

/// The first font of a CSS list that we have: (`MAIL_FONTS` index, monospace).
fn font_family(v: &str) -> (Option<u8>, bool) {
    for f in v.to_ascii_lowercase().split(',') {
        let f = f.trim().trim_matches(['"', '\'']).trim();
        let name = match f {
            "helvetica" | "helvetica neue" | "sans-serif" | "arial nova" | "liberation sans" => "arial",
            "times" | "serif" => "times new roman",
            "segoe ui" | "system-ui" | "-apple-system" | "blinkmacsystemfont" => return (None, false),
            "courier" | "courier new" | "consolas" | "monospace" | "menlo" | "monaco" | "lucida console" => return (None, true),
            f => f,
        };
        if let Some(i) = crate::theme::MAIL_FONTS.iter().position(|m| m.0 == name) {
            return (Some(i as u8), false);
        }
    }
    (None, false)
}

fn html_align(a: &str) -> Option<Align> {
    match a.trim().to_ascii_lowercase().as_str() {
        "center" | "middle" => Some(Align::Center),
        "right" => Some(Align::Max),
        "left" | "justify" => Some(Align::Min),
        _ => None,
    }
}

fn vertical(v: &str) -> Option<VAlign> {
    match v.trim().to_ascii_lowercase().as_str() {
        "top" | "text-top" => Some(VAlign::Top),
        "middle" | "center" | "absmiddle" => Some(VAlign::Middle),
        "bottom" | "text-bottom" => Some(VAlign::Bottom),
        "baseline" => Some(VAlign::Baseline),
        _ => None,
    }
}

/// `<font size=1..7>`
fn html_font_size(v: &str) -> Option<f32> {
    let n: i32 = v.trim().trim_start_matches('+').parse().ok()?;
    let n = if v.trim().starts_with('+') { 3 + n } else if v.trim().starts_with('-') { 3 + n } else { n };
    Some(match n.clamp(1, 7) {
        1 => 10.0,
        2 => 13.0,
        3 => 14.0,
        4 => 18.0,
        5 => 24.0,
        6 => 32.0,
        _ => 48.0,
    })
}

// ------------------------------------------------------------------ compile

pub struct Compiler<'a> {
    css: &'a [Rule],
    /// pictures or text that refer to a remote server
    pub remote_images: bool,
    pub quotes: bool,
    next_quote: usize,
}

const BLOCK_TAGS: &[&str] = &["div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre", "table", "hr", "center", "section", "article", "header", "footer", "address", "figure", "figcaption", "nav", "aside", "main", "dl", "dt", "dd", "details", "summary", "tr", "td", "th", "caption", "fieldset", "legend", "body"];

fn quote_marker(el: &El) -> bool {
    el.has_class("gmail_quote") || el.has_class("gmail_extra") || el.has_class("yahoo_quoted") || el.has_class("moz-cite-prefix") || matches!(el.attr("id"), Some("appendonsend") | Some("divRplyFwdMsg") | Some("mail-editor-reference-message-container")) || el.tag == "blockquote" && el.attr("type") == Some("cite")
}

/// The last declaration of a property, which is the one that counts.
fn find<'d>(decls: &'d [Decl], name: &str) -> Option<&'d str> {
    decls.iter().rev().find(|d| d.name == name).map(|d| d.value.trim())
}

impl<'a> Compiler<'a> {
    pub fn new(css: &'a [Rule], quotes: bool) -> Self {
        Compiler { css, remote_images: false, quotes, next_quote: 0 }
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
        d.into_iter().map(|(_, d)| d).collect()
    }

    pub fn compile(&mut self, root: &El) -> Vec<Block> {
        let rtl = root.attr("dir").filter(|d| d.eq_ignore_ascii_case("rtl")).map(|_| true);
        let st = St { fmt: Fmt::default(), align: None, place: None, link: None, white: White::Normal, rtl, line: Line::Times(LINE), in_table: false, case: 0, bullets: true };
        let mut out = vec![];
        let mut flow = vec![];
        self.children(root, &st, &mut vec![], &mut out, &mut flow);
        flush(&mut out, &mut flow, &st);
        out
    }

    fn children<'e>(&mut self, el: &'e El, st: &St, above: &mut Vec<&'e El>, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        above.push(el);
        let mut quote_seen = false;
        for k in &el.kids {
            match k {
                // an answer written under the quote stays with it
                Node::Text(t) if quote_seen => {
                    let mut f = vec![];
                    text(t, st, &mut f);
                    if let Some(Block::Quote { kids, .. }) = out.last_mut() {
                        flush(kids, &mut f, st);
                    } else {
                        flow.append(&mut f);
                    }
                }
                Node::Text(t) => text(t, st, flow),
                Node::El(e) if quote_seen || self.quotes && quote_marker(e) => {
                    // everything from the quote on is the earlier conversation
                    flush(out, flow, st);
                    let mut q = vec![];
                    let mut qf = vec![];
                    // one "•••" opens all of it, also the quotes inside
                    let quotes = std::mem::replace(&mut self.quotes, false);
                    self.element(e, st, above, &mut q, &mut qf);
                    self.quotes = quotes;
                    flush(&mut q, &mut qf, st);
                    if let Some(Block::Quote { kids, .. }) = out.last_mut() {
                        kids.extend(q);
                    } else if !q.is_empty() {
                        self.next_quote += 1;
                        out.push(Block::Quote { id: self.next_quote, kids: q });
                    }
                    // an empty one hides nothing after it
                    quote_seen = matches!(out.last(), Some(Block::Quote { .. }));
                }
                Node::El(e) => self.element(e, st, above, out, flow),
            }
        }
        above.pop();
    }

    /// Works out an element's styles. None if it isn't shown.
    fn style(&self, el: &El, parent: &St, above: &[&El]) -> Option<(St, BoxStyle, Display, Vec<Decl>)> {
        let tag = el.tag.as_str();
        let decls = self.decls(el, above);
        let is = |k: &str, v: &str| find(&decls, k).is_some_and(|x| x.eq_ignore_ascii_case(v));
        if is("display", "none") || el.attr("hidden").is_some() || is("visibility", "hidden") || is("opacity", "0") {
            return None;
        }
        let zero = |k: &str| find(&decls, k).is_some_and(|v| matches!(parse_len(v, 14.0), Some(Len::Px(p) | Len::Pct(p)) if p == 0.0));
        if (zero("max-height") || zero("height") || zero("max-width") && zero("width")) && is("overflow", "hidden") {
            return None; // hidden preview text
        }
        let mut st = parent.clone();
        let mut b = BoxStyle { place: parent.place.unwrap_or(if parent.rtl == Some(true) { Align::Max } else { Align::Min }), ..Default::default() };
        let f = &mut st.fmt;
        let mut vmargin = 0.0; // in em
        let cell = matches!(tag, "td" | "th");
        match tag {
            "b" | "strong" => f.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" | "address" => f.italic = true,
            "u" | "ins" => f.underline = true,
            "s" | "strike" | "del" => f.strike = true,
            "code" | "tt" | "kbd" | "samp" => f.mono = true,
            "small" => f.size *= 0.83,
            "big" => f.size *= 1.2,
            "sup" | "sub" => {
                f.size *= 0.83;
                f.sup = true
            }
            "mark" => f.bg = Some(Color32::from_rgb(0xff, 0xf3, 0x80)),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let (k, m) = [(2.0, 0.67), (1.5, 0.83), (1.17, 1.0), (1.0, 1.33), (0.83, 1.67), (0.67, 2.33)][(tag.as_bytes()[1] - b'1') as usize];
                f.size *= k;
                f.bold = true;
                vmargin = m;
            }
            "p" | "dl" | "blockquote" => vmargin = 1.0,
            "ul" | "ol" => vmargin = if above.iter().any(|e| matches!(e.tag.as_str(), "ul" | "ol")) { 0.0 } else { 1.0 },
            "pre" => {
                f.mono = true;
                st.white = White::Pre;
                vmargin = 1.0;
            }
            "center" => {
                st.align = Some(Align::Center);
                st.place = Some(Align::Center);
            }
            "a" => {
                if let Some(h) = el.attr("href") {
                    let h = h.trim();
                    if !h.is_empty() && !h.starts_with('#') && !h.to_ascii_lowercase().starts_with("javascript:") {
                        st.link = Some(h.to_string());
                        f.color = Some(Color32::from_rgb(0x1a, 0x0d, 0xab));
                        f.underline = true;
                    }
                }
            }
            "font" => {
                if let Some(c) = el.attr("color").and_then(parse_color) {
                    f.color = Some(c);
                }
                if let Some(s) = el.attr("size").and_then(html_font_size) {
                    f.size = s;
                }
                if let Some(v) = el.attr("face") {
                    (f.family, f.mono) = font_family(v);
                }
            }
            "th" => {
                f.bold = true;
                st.align = Some(Align::Center);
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
        let attr_len = |k: &str| el.attr(k).and_then(|w| parse_len(w, 14.0)).filter(|l| l.of(100.0) > 0.0);
        if cell || matches!(tag, "table" | "img" | "hr") {
            b.width = attr_len("width");
            if let Some(Len::Px(h)) = attr_len("height") {
                b.height = h;
            }
        }
        b.border_box = tag == "table" || cell && b.width.is_some() && find(&decls, "width").is_none();
        if cell {
            b.valign = VAlign::Middle;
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
                ("img", a) => b.valign = vertical(a).unwrap_or_default(),
                _ => {
                    if let Some(a) = html_align(a) {
                        st.align = Some(a);
                        st.place = Some(a);
                    }
                }
            }
        }
        if tag == "table" {
            // `align` on what is around a table places the table; it doesn't reach the text in it
            if st.place.take().is_some() {
                st.align = None;
            }
            st.in_table = true;
        }
        // the font size first: em lengths depend on it
        for d in &decls {
            if d.name == "font-size" {
                if let Some(s) = font_size(&d.value, parent.fmt.size) {
                    st.fmt.size = s
                }
            } else if d.name == "font" {
                let t = tokens(&d.value);
                for (i, part) in t.iter().enumerate() {
                    let (first, line) = part.split_once('/').map_or((*part, None), |(a, b)| (a, Some(b)));
                    let sized = first.starts_with(|c: char| c.is_ascii_digit()) && !first.bytes().all(|b| b.is_ascii_digit()) || matches!(first, "small" | "medium" | "large");
                    if sized {
                        if let Some(s) = font_size(first, parent.fmt.size) {
                            st.fmt.size = s;
                        }
                        if let Some(l) = line {
                            set_line(&mut st, l);
                        }
                        (st.fmt.family, st.fmt.mono) = font_family(&t[i + 1..].join(" "));
                        break;
                    }
                    match *part {
                        "bold" | "600" | "700" | "800" => st.fmt.bold = true,
                        "italic" => st.fmt.italic = true,
                        _ => {}
                    }
                }
            }
        }
        let em = st.fmt.size;
        // the side lists are indented from (a direction set in CSS counts too)
        let rtl = find(&decls, "direction").map_or(st.rtl == Some(true), |d| d.eq_ignore_ascii_case("rtl"));
        let start = if rtl { 1 } else { 3 };
        b.margin[0] = Len::Px(vmargin * em);
        b.margin[2] = Len::Px(vmargin * em);
        match tag {
            "blockquote" => (b.margin[1], b.margin[3]) = (Len::Px(40.0), Len::Px(40.0)),
            "ul" | "ol" => b.pad[start] = Len::Px(40.0),
            "dd" => b.margin[start] = Len::Px(40.0),
            _ => {}
        }
        let mut display = if BLOCK_TAGS.contains(&tag) { Display::Block } else { Display::Inline };
        let (mut bw, mut bs, mut bc) = ([None::<f32>; 4], [false; 4], [None::<Color32>; 4]);
        let len = |v: &str| parse_len(v, em);
        let some_len = |v: &str| parse_len(v, em).unwrap_or(Len::Px(0.0));
        let round = |v: &str| parse_len(tokens(v).first().unwrap_or(&""), em).map_or(0.0, |l| l.of(60.0)).clamp(0.0, 100.0);
        let bwidth = |v: &str| match v {
            "thin" => Some(1.0),
            "medium" => Some(3.0),
            "thick" => Some(5.0),
            v => px(v, em),
        };
        let solid = |v: &str| matches!(v, "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset");
        // a see-through line takes room, but isn't drawn in the text's color
        let line_color = |v: &str| parse_color(v).or((v == "transparent" || v.starts_with("rgba")).then_some(Color32::TRANSPARENT));
        let bline = |v: &str| {
            let t = tokens(v);
            (t.iter().find_map(|t| bwidth(t)), t.iter().any(|t| solid(t)), t.iter().filter(|t| bwidth(t).is_none()).find_map(|t| line_color(t)))
        };
        for d in &decls {
            let v = d.value.as_str();
            let low = v.trim().to_ascii_lowercase();
            if low == "inherit" {
                continue;
            }
            match d.name.as_str() {
                "color" => {
                    if let Some(c) = parse_color(v) {
                        st.fmt.color = Some(c)
                    }
                }
                "background-color" => {
                    let c = parse_color(v);
                    if c.is_some() || matches!(low.as_str(), "transparent" | "initial" | "unset" | "none") || low.starts_with("rgba") {
                        b.bg = c;
                    }
                }
                "background" | "background-image" => {
                    let c = tokens(v).into_iter().find_map(|t| match t.split_once("gradient(") {
                        // the first color stands in for a gradient
                        Some((_, g)) => {
                            let at = g.find(['#']).into_iter().chain(g.find("rgb")).min()?;
                            let end = if g[at..].starts_with('#') { g[at..].find([',', ' ', ')']).unwrap_or(g.len() - at) } else { g[at..].find(')')? + 1 };
                            parse_color(&g[at..at + end])
                        }
                        None => parse_color(t),
                    });
                    if c.is_some() {
                        b.bg = c;
                    } else if d.name == "background" && !low.contains("url(") {
                        b.bg = None;
                    }
                }
                "font-weight" => st.fmt.bold = matches!(low.as_str(), "bold" | "bolder" | "600" | "700" | "800" | "900"),
                "font-style" => st.fmt.italic = low.contains("italic") || low.contains("oblique"),
                "font-family" => (st.fmt.family, st.fmt.mono) = font_family(v),
                "line-height" => set_line(&mut st, v),
                "letter-spacing" => st.fmt.spacing = px(v, em).unwrap_or(0.0).clamp(-2.0, 20.0),
                "text-transform" => {
                    st.case = match low.as_str() {
                        "uppercase" => 1,
                        "lowercase" => 2,
                        "capitalize" => 3,
                        _ => 0,
                    }
                }
                "text-decoration" | "text-decoration-line" => {
                    st.fmt.underline = low.contains("underline");
                    st.fmt.strike = low.contains("line-through");
                }
                "text-align" => {
                    let a = match low.as_str() {
                        "center" | "-webkit-center" => Some(Align::Center),
                        "right" | "-webkit-right" => Some(Align::Max),
                        "left" | "-webkit-left" => Some(Align::Min),
                        "end" => Some(if st.rtl == Some(true) { Align::Min } else { Align::Max }),
                        "start" | "justify" | "initial" => None,
                        _ => continue,
                    };
                    st.align = a;
                    st.place = if low.starts_with('-') { a } else { None };
                }
                "direction" => st.rtl = Some(low == "rtl"),
                "white-space" => {
                    st.fmt.nowrap = low == "nowrap" || low == "pre";
                    st.white = match low.as_str() {
                        "pre" | "pre-wrap" | "break-spaces" => White::Pre,
                        "pre-line" => White::Line,
                        _ => White::Normal,
                    };
                }
                "list-style" | "list-style-type" => st.bullets = !low.contains("none"),
                "padding" => b.pad = four(v, some_len).unwrap_or(b.pad),
                "margin" => {
                    if let Some(m) = four(v, |x| (x.eq_ignore_ascii_case("auto"), some_len(x))) {
                        b.auto = m.map(|x| x.0);
                        b.margin = m.map(|x| x.1);
                    }
                }
                "width" => {
                    if let Some(l) = len(v) {
                        b.width = Some(l);
                    } else if low == "auto" {
                        b.width = None;
                    }
                }
                "max-width" => b.max_w = len(v),
                "min-width" => b.min_w = len(v),
                "height" | "min-height" => {
                    if let Some(Len::Px(h)) = len(v) {
                        b.height = h;
                    } else if low == "auto" {
                        b.height = 0.0;
                    }
                }
                "box-sizing" => b.border_box = low == "border-box" || tag == "table",
                "border" => {
                    let (w, s, c) = bline(v);
                    (bw, bs, bc) = ([w; 4], [s; 4], [c; 4]);
                }
                "border-width" => bw = four(v, bwidth).unwrap_or(bw),
                "border-style" => bs = four(v, solid).unwrap_or(bs),
                "border-color" => bc = four(v, line_color).unwrap_or(bc),
                "border-radius" => b.radius = four(v.split('/').next().unwrap_or(""), round).unwrap_or(b.radius),
                "border-top-left-radius" => b.radius[0] = round(v),
                "border-top-right-radius" => b.radius[1] = round(v),
                "border-bottom-right-radius" => b.radius[2] = round(v),
                "border-bottom-left-radius" => b.radius[3] = round(v),
                "float" => {
                    b.float = match low.as_str() {
                        "left" | "inline-start" => Some(Side::Left),
                        "right" | "inline-end" => Some(Side::Right),
                        _ => None,
                    }
                }
                "clear" => b.clear = low != "none",
                "vertical-align" => b.valign = vertical(v).unwrap_or(b.valign),
                "overflow" | "overflow-x" => b.root |= low == "hidden" || low == "auto",
                "display" => {
                    display = match low.as_str() {
                        "inline" | "contents" => Display::Inline,
                        "inline-block" | "inline-table" | "inline-flex" => Display::InlineBlock,
                        "flex" => Display::Flex,
                        "block" | "table" | "grid" | "list-item" | "flow-root" | "table-row" => Display::Block,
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
                                "style" => bs[i] = solid(v),
                                "color" => bc[i] = line_color(v),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        for i in 0..4 {
            if bs[i] {
                b.border[i] = (bw[i].unwrap_or(3.0).clamp(0.0, 40.0), bc[i].or(st.fmt.color).unwrap_or(Color32::from_gray(0x80)));
            }
        }
        // a line under words is an underline
        if display == Display::Inline && b.border[2].0 > 0.0 && b.border[..2].iter().chain(&b.border[3..]).all(|b| b.0 == 0.0) && b.pad[1] == Len::Px(0.0) && b.pad[3] == Len::Px(0.0) {
            st.fmt.underline = true;
            b.border[2].0 = 0.0;
            b.pad = ZERO;
        }
        for p in &mut b.pad {
            let (Len::Px(v) | Len::Pct(v)) = p;
            *v = v.max(0.0);
        }
        if b.bg.is_some() {
            st.fmt.bg = None;
        }
        st.fmt.lh = match st.line {
            Line::Times(k) => st.fmt.size * k,
            Line::Px(p) => p,
        };
        b.rtl = st.rtl == Some(true);
        if tag == "a" {
            b.link = st.link.clone();
        }
        Some((st, b, display, decls))
    }

    fn element<'e>(&mut self, el: &'e El, parent: &St, above: &mut Vec<&'e El>, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let tag = el.tag.as_str();
        if matches!(tag, "head" | "input" | "select" | "map" | "area" | "video" | "audio" | "canvas" | "col") {
            return;
        }
        let Some((mut st, mut b, display, decls)) = self.style(el, parent, above) else { return };
        match tag {
            "br" => {
                if b.clear || el.attr("clear").is_some() {
                    flush(out, flow, parent);
                    out.push(Block::Box { st: BoxStyle { clear: true, ..Default::default() }, kids: vec![] });
                } else {
                    flow.push(Inline::Break);
                }
                return;
            }
            "img" => return self.img(el, b, display, &st, parent, &decls, out, flow),
            "hr" => {
                flush(out, flow, parent);
                let colored = b.bg.is_some() || b.bordered();
                if !colored && b.height <= 1.0 {
                    out.push(Block::Rule);
                    return;
                }
                if !decls.iter().any(|d| d.name.starts_with("margin")) {
                    (b.margin[0], b.margin[2]) = (Len::Px(7.0), Len::Px(7.0));
                }
                if !colored {
                    b.bg = Some(Color32::from_gray(0xbb));
                }
                out.push(Block::Box { st: b, kids: vec![] });
                return;
            }
            "table" => return self.table(el, b, display, &st, parent, &decls, above, out, flow),
            "ul" | "ol" => {
                flush(out, flow, parent);
                if !decls.iter().any(|d| d.name.starts_with("list-style")) {
                    st.bullets = true;
                }
                let mut items = vec![];
                let mut n = el.attr("start").and_then(|s| s.parse::<i32>().ok()).unwrap_or(1);
                above.push(el);
                for k in &el.kids {
                    let mut f = vec![];
                    match k {
                        Node::El(li) if li.tag == "li" => {
                            let marker = if tag == "ol" { format!("{n}.") } else { "•".to_string() };
                            n += 1;
                            let Some((lst, mut lb, _, _)) = self.style(li, &st, above) else { continue };
                            let mut kids = vec![];
                            self.children(li, &lst, above, &mut kids, &mut f);
                            flush(&mut kids, &mut f, &lst);
                            if lst.bullets {
                                // the bullet looks like the text it stands next to
                                let fmt = first_fmt(&kids).map_or(lst.fmt.clone(), |f| Fmt { underline: false, strike: false, bg: None, ..f });
                                lb.marker = Some((marker, fmt));
                            }
                            // a Hebrew item without a direction of its own
                            lb.rtl = lst.rtl.unwrap_or_else(|| crate::bidi::starts_rtl(&plain_text_of(&kids)));
                            items.push(Block::Box { st: lb, kids });
                            continue;
                        }
                        Node::El(other) => self.element(other, &st, above, &mut items, &mut f),
                        Node::Text(t) => text(t, &st, &mut f),
                    }
                    flush(&mut items, &mut f, &st);
                }
                above.pop();
                if st.rtl.is_none() && b.pad[1] == Len::Px(0.0) && items.iter().any(|i| matches!(i, Block::Box { st, .. } if st.rtl)) {
                    b.pad.swap(1, 3);
                }
                out.push(Block::Box { st: b, kids: items });
                return;
            }
            _ => {}
        }
        let mut kids = vec![];
        let mut f = vec![];
        if display != Display::Block && display != Display::Flex && b.float.is_none() {
            if display != Display::InlineBlock && !b.chip() {
                // just words
                if let Some(c) = b.bg {
                    st.fmt.bg = Some(c);
                }
                self.children(el, &st, above, out, flow);
                return;
            }
            st.place = None;
            self.children(el, &st, above, &mut kids, &mut f);
            if b.trivial() && kids.is_empty() && !f.iter().any(|i| matches!(i, Inline::Object(_))) {
                flow.append(&mut f);
                return;
            }
            flush(&mut kids, &mut f, &st);
            if !kids.is_empty() || b.width.is_some() && b.height > 0.0 {
                b.root = true;
                flow.push(Inline::Object(Block::Box { st: b, kids }));
            }
            return;
        }
        flush(out, flow, parent);
        if display == Display::Flex && !find(&decls, "flex-direction").is_some_and(|v| v.contains("column")) {
            // a row of boxes, laid out like a table with one row
            let mut cells = vec![];
            above.push(el);
            for k in &el.kids {
                let mut ck = vec![];
                match k {
                    Node::Text(t) => text(t, &st, &mut f),
                    Node::El(e) => self.element(e, &st, above, &mut ck, &mut f),
                }
                flush(&mut ck, &mut f, &st);
                if !ck.is_empty() {
                    cells.push(Cell { st: BoxStyle { valign: VAlign::Top, root: true, ..Default::default() }, kids: ck, colspan: 1, rowspan: 1 });
                }
            }
            above.pop();
            if !cells.is_empty() {
                let place = if find(&decls, "justify-content").is_some_and(|v| v.contains("center")) { Align::Center } else if b.rtl { Align::Max } else { Align::Min };
                kids.push(Block::Table(Table { st: BoxStyle { place, rtl: b.rtl, ..Default::default() }, rows: vec![Row { cells, ..Default::default() }], spacing: 0.0, collapse: false, fixed: false }));
            }
        } else {
            self.children(el, &st, above, &mut kids, &mut f);
            flush(&mut kids, &mut f, &st);
        }
        if kids.is_empty() && b.bg.is_none() && b.height == 0.0 && !b.bordered() && b.pad[0] == Len::Px(0.0) && b.pad[2] == Len::Px(0.0) && !b.clear {
            return;
        }
        // drop pointless wrappers
        if b.trivial() && !b.root {
            out.extend(kids);
            return;
        }
        out.push(Block::Box { st: b, kids });
    }

    #[allow(clippy::too_many_arguments)]
    fn img(&mut self, el: &El, mut b: BoxStyle, display: Display, st: &St, parent: &St, decls: &[Decl], out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let src = el.attr("src").unwrap_or("").trim().to_string();
        let h = (b.height > 0.0).then_some(b.height);
        // tracking pixels
        let none = |k: &str| find(decls, k).or(el.attr(k)).is_some_and(|v| matches!(parse_len(v, 14.0), Some(Len::Px(p)) if p == 0.0));
        if none("width") || none("height") {
            return;
        }
        let thin = matches!(b.width, Some(Len::Px(x)) if x <= 1.0);
        if src.is_empty() || thin && h.is_none_or(|h| h <= 3.0) || h.is_some_and(|h| h <= 1.0) && !matches!(b.width, Some(Len::Pct(_))) {
            return;
        }
        if src.starts_with("http") {
            self.remote_images = true;
        }
        let max_h = find(decls, "max-height").and_then(|v| px(v, st.fmt.size));
        let img = Inline::Image(Img { src, w: b.width, h, max_w: b.max_w, max_h, link: st.link.clone(), alt: el.attr("alt").unwrap_or("").to_string(), valign: b.valign, radius: b.radius });
        (b.width, b.max_w, b.min_w, b.height) = (None, None, None, 0.0);
        let blocky = display == Display::Block || b.float.is_some();
        if b.trivial() && !blocky {
            flow.push(img);
            return;
        }
        // a block picture is alone on its line, without room for letters under it
        let align = if b.auto[1] && b.auto[3] { Align::Center } else if b.auto[3] { Align::Max } else { b.place };
        let kids = vec![Block::Flow(Flow { items: vec![img], align: Some(if blocky { align } else { Align::Min }), rtl: None, strut: (0.0, 0.0) })];
        b.root = true;
        if blocky {
            b.auto = [false; 4];
            flush(out, flow, parent);
            out.push(Block::Box { st: b, kids });
        } else {
            flow.push(Inline::Object(Block::Box { st: b, kids }));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn table<'e>(&mut self, el: &'e El, mut b: BoxStyle, display: Display, st: &St, parent: &St, decls: &[Decl], above: &mut Vec<&'e El>, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let num = |k: &str, d: f32| el.attr(k).map_or(d, |v| v.trim().trim_end_matches("px").parse::<f32>().unwrap_or(d)).clamp(0.0, 60.0);
        let collapse = find(decls, "border-collapse") == Some("collapse");
        let spacing = match find(decls, "border-spacing").and_then(|v| px(v.split_whitespace().next()?, 14.0)) {
            _ if collapse => 0.0,
            Some(s) => s,
            None => num("cellspacing", 2.0),
        };
        let lines = num("border", if el.attr("border").is_some() { 1.0 } else { 0.0 });
        if lines > 0.0 && !decls.iter().any(|d| d.name.starts_with("border") && d.name != "border-collapse" && d.name != "border-spacing") {
            b.border = [(if collapse { 1.0 } else { lines }, Color32::from_gray(0x99)); 4];
        }
        let mut rows = vec![];
        let mut stray = vec![];
        above.push(el);
        self.rows(el, st, num("cellpadding", 1.0), lines > 0.0, above, &mut rows, &mut stray);
        above.pop();
        let inline = display == Display::InlineBlock && b.float.is_none();
        if !inline {
            flush(out, flow, parent);
        }
        // what isn't in a cell goes above the table, as browsers do
        out.extend(stray);
        if rows.is_empty() {
            return;
        }
        let t = Block::Table(Table { st: b, rows, spacing, collapse, fixed: find(decls, "table-layout") == Some("fixed") });
        if inline { flow.push(Inline::Object(t)) } else { out.push(t) }
    }

    #[allow(clippy::too_many_arguments)]
    fn rows<'e>(&mut self, el: &'e El, st: &St, cellpad: f32, lines: bool, above: &mut Vec<&'e El>, rows: &mut Vec<Row>, stray: &mut Vec<Block>) {
        fn has_rows(e: &El) -> bool {
            e.tag != "table" && e.kids.iter().any(|k| matches!(k, Node::El(e) if e.tag == "tr" || has_rows(e)))
        }
        for k in &el.kids {
            let mut f = vec![];
            let e = match k {
                Node::El(e) => e,
                Node::Text(t) => {
                    text(t, st, &mut f);
                    flush(stray, &mut f, st);
                    continue;
                }
            };
            if e.tag != "tr" {
                if has_rows(e) {
                    above.push(e);
                    self.rows(e, st, cellpad, lines, above, rows, stray);
                    above.pop();
                } else {
                    self.element(e, st, above, stray, &mut f);
                    flush(stray, &mut f, st);
                }
                continue;
            }
            let Some((row_st, rb, _, rd)) = self.style(e, st, above) else { continue };
            let mut row = Row { bg: rb.bg, height: e.attr("height").and_then(|h| px(h, 14.0)).unwrap_or(0.0).max(rb.height), cells: vec![] };
            let row_v = find(&rd, "vertical-align").and_then(vertical).or(e.attr("valign").and_then(vertical));
            above.push(e);
            for c in &e.kids {
                let Node::El(td) = c else { continue };
                let mut kids = vec![];
                if !matches!(td.tag.as_str(), "td" | "th") {
                    // broken markup: content straight in a row still shows
                    self.element(td, &row_st, above, &mut kids, &mut f);
                    flush(&mut kids, &mut f, &row_st);
                    if !kids.is_empty() {
                        row.cells.push(Cell { st: BoxStyle { root: true, ..Default::default() }, kids, colspan: 1, rowspan: 1 });
                    }
                    continue;
                }
                let Some((cst, mut cb, display, d)) = self.style(td, &row_st, above) else { continue };
                let has = |k: &str| d.iter().any(|d| d.name == k);
                for (i, s) in ["padding-top", "padding-right", "padding-bottom", "padding-left"].iter().enumerate() {
                    if !has("padding") && !has(s) {
                        cb.pad[i] = Len::Px(cellpad);
                    }
                }
                if td.attr("valign").is_none() && !has("vertical-align") {
                    cb.valign = row_v.unwrap_or(cb.valign);
                }
                if lines && !d.iter().any(|d| d.name.starts_with("border")) {
                    cb.border = [(1.0, Color32::from_gray(0x99)); 4];
                }
                cb.margin = ZERO;
                cb.auto = [false; 4];
                cb.root = true;
                cb.float = None;
                self.children(td, &cst, above, &mut kids, &mut f);
                flush(&mut kids, &mut f, &cst);
                // cells turned into blocks stack on top of each other
                if display == Display::Block && has("display") && !row.cells.is_empty() {
                    let cells = std::mem::take(&mut row.cells);
                    rows.push(Row { cells, bg: row.bg, height: 0.0 });
                }
                let span = |k: &str, max: usize| td.attr(k).and_then(|c| c.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, max);
                row.cells.push(Cell { st: cb, kids, colspan: span("colspan", 60), rowspan: span("rowspan", 200) });
            }
            above.pop();
            if !row.cells.is_empty() {
                rows.push(row);
            }
        }
    }
}

fn set_line(st: &mut St, v: &str) {
    let v = v.trim();
    if v == "normal" {
        st.line = Line::Times(1.2);
    } else if let Ok(k) = v.parse::<f32>() {
        st.line = Line::Times(k.clamp(0.0, 10.0));
    } else if let Some(l) = parse_len(v, st.fmt.size) {
        st.line = Line::Px(l.of(st.fmt.size).clamp(0.0, 600.0));
    }
}

fn first_fmt(b: &[Block]) -> Option<Fmt> {
    b.iter().find_map(|b| match b {
        Block::Flow(f) => f.items.iter().find_map(|i| if let Inline::Text { fmt, .. } = i { Some(fmt.clone()) } else { None }),
        Block::Box { kids, .. } => first_fmt(kids),
        _ => None,
    })
}

/// Adds text to the paragraph being built.
fn text(t: &str, st: &St, flow: &mut Vec<Inline>) {
    if st.fmt.size < 1.0 {
        return;
    }
    let mut add = |t: String| {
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
        if !t.is_empty() {
            flow.push(Inline::Text { text: t, fmt: st.fmt.clone(), link: st.link.clone() });
        }
    };
    if st.white == White::Normal {
        add(collapse(t));
        return;
    }
    let t = t.replace("\r\n", "\n");
    for (i, line) in t.split('\n').enumerate() {
        if i > 0 {
            flow.push(Inline::Break);
        }
        let line = if st.white == White::Line { collapse(line) } else { line.replace('\t', "        ") };
        if !line.is_empty() {
            flow.push(Inline::Text { text: line, fmt: st.fmt.clone(), link: st.link.clone() });
        }
    }
}

fn collapse(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut space = false;
    for c in t.chars() {
        if c == ' ' || c == '\n' || c == '\r' || c == '\t' || c == '\u{200b}' || c == '\u{feff}' {
            if c != '\u{200b}' && c != '\u{feff}' {
                space = true;
            }
        } else if c == '\u{ad}' || c == '\u{34f}' || c == '\u{200c}' && false {
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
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
                _ => end = false,
            }
        }
        items.retain(|i| !matches!(i, Inline::Text { text, .. } if text.is_empty()));
    }
    if items.iter().all(|i| matches!(i, Inline::Break)) {
        if !items.is_empty() && st.fmt.size >= 1.0 {
            out.push(Block::Space(st.fmt.lh * items.len() as f32));
        }
        return;
    }
    if matches!(items.last(), Some(Inline::Break)) {
        items.pop(); // ends the last line, doesn't start another
    }
    // Hebrew without a declared direction reads from the right; inside a layout table it stays
    // on the side the table puts it
    let align = st.align.or((st.in_table && st.rtl.is_none()).then_some(Align::Min));
    out.push(Block::Flow(Flow { items, align, rtl: st.rtl, strut: (st.fmt.size, st.fmt.lh) }));
}

/// A plain-text body: paragraphs, clickable links, and quoted ("> ") lines.
pub fn plain(text: &str, quotes: bool) -> Vec<Block> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    // the "On <date>, <who> wrote:" line that starts the quoted part
    let mut quote_at = None;
    if quotes {
        for (i, l) in lines.iter().enumerate() {
            let next_quoted = lines.get(i + 1).is_some_and(|n| n.starts_with('>')) || lines.get(i + 2).is_some_and(|n| n.starts_with('>'));
            if (l.trim_end().ends_with("wrote:") || l.trim_end().ends_with("כתב/ה:") || l.trim_end().ends_with(':') && l.contains("<") && l.contains("@")) && next_quoted {
                quote_at = Some(i);
                break;
            }
            if l.starts_with('>') && lines[i..].iter().all(|x| x.starts_with('>') || x.trim().is_empty()) {
                quote_at = Some(i);
                break;
            }
            if l.trim() == "-----Original Message-----" || l.starts_with("---------- Forwarded message") && false {
                quote_at = Some(i);
                break;
            }
        }
    }
    let (body, quoted) = match quote_at {
        Some(i) => (&lines[..i], Some(&lines[i..])),
        None => (&lines[..], None),
    };
    let mut out = plain_lines(body);
    if let Some(q) = quoted {
        out.push(Block::Quote { id: 1, kids: plain_lines(q) });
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
            items.extend(linkify(l, &Fmt::default()));
        }
        // each line in the direction of its own first letter
        let f = Fmt::default();
        out.push(Block::Flow(Flow { items, align: None, rtl: None, strut: (f.size, f.lh) }));
        out.push(Block::Space(10.0));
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
        let mut st = BoxStyle { margin: [Len::Px(2.0), Len::Px(0.0), Len::Px(6.0), Len::Px(0.0)], rtl, ..Default::default() };
        st.pad[side] = Len::Px(12.0);
        st.border[side] = (1.5, Color32::from_gray(0xcc));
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

/// Finds web addresses and mail addresses in plain text.
pub fn linkify(s: &str, fmt: &Fmt) -> Vec<Inline> {
    let mut out = vec![];
    let mut last = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let starts = rest.starts_with("http://") || rest.starts_with("https://") || rest.starts_with("www.");
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if starts && boundary {
            let end = rest.find(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"').unwrap_or(rest.len());
            let mut url = &rest[..end];
            url = url.trim_end_matches(['.', ',', ')', ';', ':', '!', '?', '\'']);
            if url.len() > 4 {
                if last < i {
                    out.push(Inline::Text { text: s[last..i].to_string(), fmt: fmt.clone(), link: None });
                }
                let href = if url.starts_with("www.") { format!("https://{url}") } else { url.to_string() };
                let mut lf = fmt.clone();
                lf.color = Some(Color32::from_rgb(0x1a, 0x0d, 0xab));
                lf.underline = true;
                out.push(Inline::Text { text: url.to_string(), fmt: lf, link: Some(href) });
                i += url.len();
                last = i;
                continue;
            }
        }
        i += rest.chars().next().map_or(1, |c| c.len_utf8());
    }
    if last < s.len() {
        out.push(Inline::Text { text: s[last..].to_string(), fmt: fmt.clone(), link: None });
    }
    out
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
                s.push('\n');
            }
            Block::Box { kids, .. } | Block::Quote { kids, .. } => s.push_str(&plain_text_of(kids)),
            Block::Table(t) => {
                for r in &t.rows {
                    for c in &r.cells {
                        s.push_str(&plain_text_of(&c.kids));
                    }
                }
            }
            _ => {}
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes() {
        let go = |h: &str| {
            let d = crate::html::parse(h);
            Compiler::new(&d.css, true).compile(&d.root)
        };
        // one fold for the whole history, and nothing written under it is lost
        let b = go("<div>Hi</div><div class=gmail_quote>On Mon:<blockquote class=gmail_quote>old</blockquote></div>my answer");
        let [Block::Box { .. } | Block::Flow(_), Block::Quote { kids, .. }] = &b[..] else { panic!("{} blocks", b.len()) };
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
        // an empty one doesn't hide the mail
        let b = go("<div class=gmail_quote></div><p>the mail</p>");
        assert!(!nested(&b) && plain_text_of(&b).contains("the mail"));
    }
}
