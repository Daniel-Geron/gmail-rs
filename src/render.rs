//! Shows a mail body with egui. The HTML tree is turned once into a small layout program
//! (`Block`s with resolved styles), which is then drawn every frame: paragraphs flow and wrap,
//! tables lay out their columns, pictures load in the background, links can be clicked and
//! text can be selected.

use crate::html::{El, Node, Rule};
use crate::bidi::Tip;
use crate::images::Images;
use egui::text::LayoutJob;
use egui::{Align, Color32, FontFamily, FontId, Rect, Sense, Stroke, TextFormat, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Px(f32),
    Pct(f32),
}

impl Len {
    fn of(self, avail: f32) -> f32 {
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
}

impl Default for Fmt {
    fn default() -> Self {
        Fmt { size: 14.0, bold: false, italic: false, underline: false, strike: false, mono: false, color: None, bg: None, sup: false }
    }
}

#[derive(Clone, Debug)]
pub enum Inline {
    Text { text: String, fmt: Fmt, link: Option<String> },
    Image { src: String, w: Option<Len>, h: Option<f32>, link: Option<String>, alt: String },
    Break,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub kids: Vec<Block>,
    pub width: Option<Len>,
    pub colspan: usize,
    pub bg: Option<Color32>,
    pub align: Align,
    pub pad: [f32; 4],
}

#[derive(Clone, Debug)]
pub enum Block {
    Flow { items: Vec<Inline>, align: Align, rtl: bool },
    Box { kids: Vec<Block>, bg: Option<Color32>, pad: [f32; 4], margin: [f32; 2], bar: Option<Color32>, width: Option<Len>, align: Align, border: Option<Color32>, radius: f32 },
    Table { rows: Vec<Vec<Cell>>, width: Option<Len>, align: Align, bg: Option<Color32>, spacing: f32 },
    Rule,
    /// Earlier messages quoted under a reply: hidden behind "•••" like Gmail does.
    Quote { kids: Vec<Block> },
    Space(f32),
}

// ------------------------------------------------------------------ styles

#[derive(Clone)]
struct St {
    fmt: Fmt,
    align: Align,
    link: Option<String>,
    pre: bool,
    rtl: Option<bool>,
}

pub fn parse_color(s: &str) -> Option<Color32> {
    let s = s.trim().to_ascii_lowercase();
    let s = s.split_whitespace().next().unwrap_or("");
    if let Some(h) = s.strip_prefix('#') {
        let v = |a: &str| u8::from_str_radix(a, 16).ok();
        return match h.len() {
            3 => Some(Color32::from_rgb(v(&h[0..1].repeat(2))?, v(&h[1..2].repeat(2))?, v(&h[2..3].repeat(2))?)),
            6 | 8 => Some(Color32::from_rgb(v(&h[0..2])?, v(&h[2..4])?, v(&h[4..6])?)),
            _ => None,
        };
    }
    if s.starts_with("rgb") {
        let inner = s.split_once('(')?.1.trim_end_matches(')');
        let n: Vec<f32> = inner.split([',', ' ', '/']).filter(|x| !x.is_empty()).filter_map(|x| {
            if let Some(p) = x.strip_suffix('%') { p.parse::<f32>().ok().map(|v| v * 2.55) } else { x.parse::<f32>().ok() }
        }).collect();
        if n.len() >= 3 {
            if n.len() >= 4 && n[3] < 0.1 {
                return None; // transparent
            }
            return Some(Color32::from_rgb(n[0] as u8, n[1] as u8, n[2] as u8));
        }
        return None;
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
    if let Some(p) = s.strip_suffix('%') {
        return p.trim().parse().ok().map(Len::Pct);
    }
    if let Some(p) = s.strip_suffix("px") {
        return p.trim().parse().ok().map(Len::Px);
    }
    if let Some(p) = s.strip_suffix("pt") {
        return p.trim().parse::<f32>().ok().map(|v| Len::Px(v * 4.0 / 3.0));
    }
    if let Some(p) = s.strip_suffix("rem") {
        return p.trim().parse::<f32>().ok().map(|v| Len::Px(v * 14.0));
    }
    if let Some(p) = s.strip_suffix("em") {
        return p.trim().parse::<f32>().ok().map(|v| Len::Px(v * em));
    }
    s.parse::<f32>().ok().map(Len::Px)
}

fn px(s: &str, em: f32) -> Option<f32> {
    match parse_len(s, em)? {
        Len::Px(p) => Some(p),
        Len::Pct(_) => None,
    }
}

/// padding: 1 to 4 values -> [top, right, bottom, left]
fn four(s: &str, em: f32) -> [f32; 4] {
    let v: Vec<f32> = s.split_whitespace().map(|x| px(x, em).unwrap_or(0.0)).collect();
    match v.len() {
        1 => [v[0]; 4],
        2 => [v[0], v[1], v[0], v[1]],
        3 => [v[0], v[1], v[2], v[1]],
        n if n >= 4 => [v[0], v[1], v[2], v[3]],
        _ => [0.0; 4],
    }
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
        "smaller" => parent * 0.85,
        "larger" => parent * 1.2,
        _ => match parse_len(v, parent)? {
            Len::Px(p) => p,
            Len::Pct(p) => parent * p / 100.0,
        },
    };
    Some(k.clamp(6.0, 60.0))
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
}

const BLOCK_TAGS: &[&str] = &["div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre", "table", "hr", "center", "section", "article", "header", "footer", "address", "figure", "figcaption", "nav", "aside", "main", "dl", "dt", "dd", "details", "summary", "tr", "td", "th", "caption", "fieldset", "legend", "body"];

fn quote_marker(el: &El) -> bool {
    el.has_class("gmail_quote") || el.has_class("gmail_extra") || el.has_class("yahoo_quoted") || el.has_class("moz-cite-prefix") || matches!(el.attr("id"), Some("appendonsend") | Some("divRplyFwdMsg") | Some("mail-editor-reference-message-container")) || el.tag == "blockquote" && el.attr("type") == Some("cite")
}

impl<'a> Compiler<'a> {
    pub fn new(css: &'a [Rule], quotes: bool) -> Self {
        Compiler { css, remote_images: false, quotes }
    }

    fn decls(&self, el: &El) -> Vec<(String, String)> {
        let mut d: Vec<(String, String)> = vec![];
        for r in self.css {
            if r.sel.matches(el) {
                d.extend(r.decls.iter().cloned());
            }
        }
        if let Some(s) = el.attr("style") {
            d.extend(crate::html::parse_decls(s));
        }
        d
    }

    pub fn compile(&mut self, root: &El) -> Vec<Block> {
        let st = St { fmt: Fmt::default(), align: Align::Min, link: None, pre: false, rtl: None };
        let mut out = vec![];
        let mut flow = vec![];
        self.children(root, &st, &mut out, &mut flow);
        flush(&mut out, &mut flow, &st);
        out
    }

    fn children(&mut self, el: &El, st: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let mut quote_seen = false;
        for k in &el.kids {
            match k {
                Node::Text(t) => {
                    if quote_seen {
                        continue;
                    }
                    let text = if st.pre { t.clone() } else { collapse(t) };
                    if !text.is_empty() {
                        if st.pre {
                            for (i, line) in text.split('\n').enumerate() {
                                if i > 0 {
                                    flow.push(Inline::Break);
                                }
                                if !line.is_empty() {
                                    flow.push(Inline::Text { text: line.replace('\t', "    "), fmt: st.fmt.clone(), link: st.link.clone() });
                                }
                            }
                        } else {
                            flow.push(Inline::Text { text, fmt: st.fmt.clone(), link: st.link.clone() });
                        }
                    }
                }
                Node::El(e) => {
                    if self.quotes && quote_marker(e) {
                        // everything from the quote on is the earlier conversation
                        flush(out, flow, st);
                        let mut q = vec![];
                        let mut qf = vec![];
                        self.element(e, st, &mut q, &mut qf);
                        flush(&mut q, &mut qf, st);
                        if let Some(Block::Quote { kids }) = out.last_mut() {
                            kids.extend(q);
                        } else {
                            out.push(Block::Quote { kids: q });
                        }
                        quote_seen = true;
                        continue;
                    }
                    if quote_seen {
                        if let Some(Block::Quote { kids }) = out.last_mut() {
                            let mut qf = vec![];
                            self.element(e, st, kids, &mut qf);
                            flush(kids, &mut qf, st);
                        }
                        continue;
                    }
                    self.element(e, st, out, flow);
                }
            }
        }
    }

    fn element(&mut self, el: &El, parent: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        let tag = el.tag.as_str();
        let decls = self.decls(el);
        let get = |k: &str| decls.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        if get("display").is_some_and(|d| d.trim() == "none") || el.attr("hidden").is_some() || get("visibility") == Some("hidden") {
            return;
        }
        if get("max-height").is_some_and(|v| v.trim().starts_with('0')) && get("overflow") == Some("hidden") {
            return; // hidden preheader text
        }
        if (get("font-size").is_some_and(|v| v.trim().starts_with('0') && !v.trim().starts_with("0.")) || get("mso-hide") == Some("all")) && tag != "img" {
            if el.kids.iter().all(|k| matches!(k, Node::Text(_))) {
                return;
            }
        }
        if matches!(tag, "head" | "button" | "input" | "select" | "map" | "area" | "video" | "audio" | "canvas") {
            return;
        }
        let mut st = parent.clone();
        let f = &mut st.fmt;
        match tag {
            "b" | "strong" | "th" => f.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" => f.italic = true,
            "u" | "ins" => f.underline = true,
            "s" | "strike" | "del" => f.strike = true,
            "code" | "tt" | "kbd" | "samp" | "pre" => f.mono = true,
            "small" => f.size = (f.size * 0.85).max(8.0),
            "big" => f.size *= 1.2,
            "sup" | "sub" => {
                f.size = (f.size * 0.75).max(8.0);
                f.sup = true
            }
            "mark" => f.bg = Some(Color32::from_rgb(0xff, 0xf3, 0x80)),
            "h1" => {
                f.size = 26.0;
                f.bold = true
            }
            "h2" => {
                f.size = 22.0;
                f.bold = true
            }
            "h3" => {
                f.size = 18.0;
                f.bold = true
            }
            "h4" | "h5" | "h6" => f.bold = true,
            "center" => st.align = Align::Center,
            "a" => {
                if let Some(h) = el.attr("href") {
                    let h = h.trim();
                    if !h.is_empty() && !h.starts_with('#') && !h.to_ascii_lowercase().starts_with("javascript:") {
                        st.link = Some(h.to_string());
                        st.fmt.color = Some(Color32::from_rgb(0x1a, 0x0d, 0xab));
                        st.fmt.underline = true;
                    }
                }
            }
            "font" => {
                if let Some(c) = el.attr("color").and_then(parse_color) {
                    st.fmt.color = Some(c);
                }
                if let Some(s) = el.attr("size").and_then(html_font_size) {
                    st.fmt.size = s;
                }
                if el.attr("face").is_some_and(|x| x.to_ascii_lowercase().contains("mono") || x.to_ascii_lowercase().contains("courier")) {
                    st.fmt.mono = true;
                }
            }
            _ => {}
        }
        if tag == "pre" {
            st.pre = true;
        }
        if let Some(a) = el.attr("align") {
            st.align = match a.to_ascii_lowercase().as_str() {
                "center" | "middle" => Align::Center,
                "right" => Align::Max,
                "left" => Align::Min,
                _ => st.align,
            };
        }
        if let Some(d) = el.attr("dir") {
            st.rtl = match d.to_ascii_lowercase().as_str() {
                "rtl" => Some(true),
                "ltr" => Some(false),
                _ => st.rtl,
            };
        }
        let mut bg = el.attr("bgcolor").and_then(parse_color);
        let mut pad = [0.0f32; 4];
        let mut width = el.attr("width").and_then(|w| parse_len(w, st.fmt.size));
        let mut border: Option<Color32> = None;
        let mut radius = 0.0;
        let mut margin_extra = [0.0f32; 2];
        for (k, v) in &decls {
            let v = v.as_str();
            match k.as_str() {
                "color" => {
                    if let Some(c) = parse_color(v) {
                        st.fmt.color = Some(c)
                    }
                }
                "background-color" => bg = parse_color(v).or(bg),
                "background" => {
                    if let Some(c) = v.split_whitespace().find_map(parse_color) {
                        bg = Some(c)
                    }
                }
                "font-size" => {
                    if let Some(s) = font_size(v, parent.fmt.size) {
                        st.fmt.size = s
                    }
                }
                "font-weight" => st.fmt.bold = matches!(v.trim(), "bold" | "bolder" | "600" | "700" | "800" | "900"),
                "font-style" => st.fmt.italic = v.contains("italic") || v.contains("oblique"),
                "font-family" => {
                    let l = v.to_ascii_lowercase();
                    st.fmt.mono = l.starts_with("monospace") || l.contains("courier") || l.contains("consolas") || l.starts_with("'courier");
                }
                "font" => {
                    for part in v.split_whitespace() {
                        if part == "bold" || part == "700" {
                            st.fmt.bold = true;
                        }
                        if let Some(s) = part.split('/').next().filter(|p| p.ends_with("px") || p.ends_with("pt")).and_then(|p| font_size(p, parent.fmt.size)) {
                            st.fmt.size = s;
                        }
                    }
                }
                "text-decoration" | "text-decoration-line" => {
                    st.fmt.underline = v.contains("underline");
                    st.fmt.strike = v.contains("line-through");
                }
                "text-align" => {
                    st.align = match v.trim() {
                        "center" => Align::Center,
                        "right" | "end" => Align::Max,
                        "left" | "start" | "justify" => Align::Min,
                        _ => st.align,
                    }
                }
                "direction" => st.rtl = Some(v.trim() == "rtl"),
                "white-space" => st.pre = v.starts_with("pre"),
                "padding" => pad = four(v, st.fmt.size),
                "padding-top" => pad[0] = px(v, st.fmt.size).unwrap_or(0.0),
                "padding-right" => pad[1] = px(v, st.fmt.size).unwrap_or(0.0),
                "padding-bottom" => pad[2] = px(v, st.fmt.size).unwrap_or(0.0),
                "padding-left" => pad[3] = px(v, st.fmt.size).unwrap_or(0.0),
                "width" | "max-width" => {
                    if let Some(l) = parse_len(v, st.fmt.size) {
                        if k == "width" || width.is_none_or(|w| matches!((w, l), (Len::Px(a), Len::Px(b)) if b < a) || matches!(w, Len::Pct(_))) {
                            width = Some(l);
                        }
                    }
                }
                "border" | "border-top" | "border-bottom" | "border-left" | "border-right" => {
                    if !v.contains("none") && !v.starts_with('0') {
                        border = v.split_whitespace().find_map(parse_color).or(border);
                    }
                }
                "border-radius" => radius = px(v.split_whitespace().next().unwrap_or("0"), st.fmt.size).unwrap_or(0.0).min(24.0),
                "margin-top" => margin_extra[0] = px(v, st.fmt.size).unwrap_or(0.0).clamp(0.0, 40.0),
                "margin-bottom" => margin_extra[1] = px(v, st.fmt.size).unwrap_or(0.0).clamp(0.0, 40.0),
                _ => {}
            }
        }
        if let Some(b) = bg {
            st.fmt.bg = None;
            let _ = b;
        }
        match tag {
            "br" => {
                flow.push(Inline::Break);
                return;
            }
            "img" => {
                let src = el.attr("src").unwrap_or("").trim().to_string();
                let w = width.or_else(|| el.attr("width").and_then(|w| parse_len(w, 14.0)));
                let h = el.attr("height").and_then(|h| px(h, 14.0)).or_else(|| get("height").and_then(|h| px(h, 14.0)));
                // tracking pixels
                if matches!(w, Some(Len::Px(x)) if x <= 3.0) || h.is_some_and(|h| h <= 3.0) || src.is_empty() {
                    return;
                }
                if src.starts_with("http") {
                    self.remote_images = true;
                }
                flow.push(Inline::Image { src, w, h, link: st.link.clone(), alt: el.attr("alt").unwrap_or("").to_string() });
                return;
            }
            "hr" => {
                flush(out, flow, parent);
                out.push(Block::Rule);
                return;
            }
            "table" => {
                flush(out, flow, parent);
                let spacing = el.attr("cellspacing").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).min(20.0);
                let cellpad = el.attr("cellpadding").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).min(30.0);
                let mut rows = vec![];
                self.rows(el, &st, cellpad, &mut rows);
                if rows.is_empty() {
                    return;
                }
                // a table's own align attribute places the table, not its text
                let place = match el.attr("align").map(|a| a.to_ascii_lowercase()) {
                    Some(a) if a == "center" => Align::Center,
                    Some(a) if a == "right" => Align::Max,
                    _ => {
                        if decls.iter().any(|(k, v)| k == "margin" && v.contains("auto") || k == "margin-left" && v == "auto") { Align::Center } else { parent.align }
                    }
                };
                // one cell that fills the table: just a box
                out.push(Block::Table { rows, width, align: place, bg, spacing });
                return;
            }
            "ul" | "ol" => {
                flush(out, flow, parent);
                let mut items = vec![];
                let mut n = el.attr("start").and_then(|s| s.parse::<i32>().ok()).unwrap_or(1);
                for k in &el.kids {
                    match k {
                        Node::El(li) if li.tag == "li" => {
                            let marker = if tag == "ol" { format!("{n}. ") } else { "•  ".to_string() };
                            n += 1;
                            let mut kids = vec![];
                            let mut f = vec![Inline::Text { text: marker, fmt: st.fmt.clone(), link: None }];
                            let lst = St { align: Align::Min, ..st.clone() };
                            self.element_contents(li, &lst, &mut kids, &mut f);
                            flush(&mut kids, &mut f, &lst);
                            items.push(Block::Box { kids, bg: None, pad: [1.0, 0.0, 1.0, 0.0], margin: [0.0, 0.0], bar: None, width: None, align: Align::Min, border: None, radius: 0.0 });
                        }
                        Node::El(other) => {
                            let mut f = vec![];
                            self.element(other, &st, &mut items, &mut f);
                            flush(&mut items, &mut f, &st);
                        }
                        Node::Text(t) if !collapse(t).trim().is_empty() => {
                            items.push(Block::Flow { items: vec![Inline::Text { text: collapse(t), fmt: st.fmt.clone(), link: None }], align: st.align, rtl: false });
                        }
                        _ => {}
                    }
                }
                out.push(Block::Box { kids: items, bg, pad: [0.0, 0.0, 0.0, 24.0], margin: [6.0, 6.0], bar: None, width: None, align: Align::Min, border: None, radius: 0.0 });
                return;
            }
            _ => {}
        }
        let is_block = BLOCK_TAGS.contains(&tag) || get("display").is_some_and(|d| d.contains("block") || d.contains("table") || d.contains("flex") || d.contains("list-item"));
        if !is_block {
            // inline element: a background or padding (buttons made of a <a>) still shows as a chip
            self.element_contents(el, &st, out, flow);
            return;
        }
        flush(out, flow, parent);
        let mut kids = vec![];
        let mut f = vec![];
        self.element_contents(el, &st, &mut kids, &mut f);
        flush(&mut kids, &mut f, &st);
        let margin = match tag {
            "p" => [0.0, st.fmt.size * 0.9],
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => [st.fmt.size * 0.4, st.fmt.size * 0.4],
            "blockquote" => [6.0, 6.0],
            "pre" => [4.0, 4.0],
            _ => [0.0, 0.0],
        };
        let margin = [margin[0] + margin_extra[0], margin[1] + margin_extra[1]];
        let (bar, pad) = if tag == "blockquote" { (Some(Color32::from_gray(0xcc)), [pad[0], pad[1], pad[2], pad[3].max(12.0)]) } else { (None, pad) };
        let pad = if tag == "pre" && bg.is_none() { [pad[0], pad[1], pad[2], pad[3]] } else { pad };
        if kids.is_empty() && bg.is_none() && margin == [0.0, 0.0] {
            return;
        }
        // drop pointless wrappers
        if bg.is_none() && pad == [0.0; 4] && margin == [0.0, 0.0] && bar.is_none() && border.is_none() && width.is_none() {
            out.extend(kids);
            return;
        }
        out.push(Block::Box { kids, bg, pad, margin, bar, width, align: st.align, border, radius });
    }

    fn element_contents(&mut self, el: &El, st: &St, out: &mut Vec<Block>, flow: &mut Vec<Inline>) {
        self.children(el, st, out, flow);
    }

    fn rows(&mut self, el: &El, st: &St, cellpad: f32, rows: &mut Vec<Vec<Cell>>) {
        for k in &el.kids {
            let Node::El(e) = k else { continue };
            match e.tag.as_str() {
                "tr" => {
                    let decls = self.decls(e);
                    if decls.iter().any(|(k, v)| k == "display" && v.trim() == "none") {
                        continue;
                    }
                    let row_bg = e.attr("bgcolor").and_then(parse_color).or_else(|| decls.iter().rev().find(|(k, _)| k == "background-color" || k == "background").and_then(|(_, v)| v.split_whitespace().find_map(parse_color)));
                    let mut row_st = st.clone();
                    if let Some(a) = e.attr("align") {
                        row_st.align = match a.to_ascii_lowercase().as_str() {
                            "center" => Align::Center,
                            "right" => Align::Max,
                            _ => Align::Min,
                        };
                    }
                    let mut cells = vec![];
                    for c in &e.kids {
                        let Node::El(td) = c else { continue };
                        if td.tag != "td" && td.tag != "th" {
                            continue;
                        }
                        let decls = self.decls(td);
                        if decls.iter().any(|(k, v)| k == "display" && v.trim() == "none") {
                            continue;
                        }
                        let mut kids = vec![];
                        let mut f = vec![];
                        // the cell's own styles (padding, background, width) are read by element()
                        let mut cell_st = row_st.clone();
                        if td.tag == "th" {
                            cell_st.fmt.bold = true;
                            cell_st.align = Align::Center;
                        }
                        let mut wrapper = vec![];
                        let fake = El { tag: "div".into(), attrs: td.attrs.iter().filter(|(k, _)| k != "width" && k != "bgcolor").cloned().collect(), kids: td.kids.clone() };
                        self.element(&fake, &cell_st, &mut wrapper, &mut f);
                        flush(&mut wrapper, &mut f, &cell_st);
                        kids.extend(wrapper);
                        let get = |k: &str| decls.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
                        let width = get("width").and_then(|w| parse_len(w, 14.0)).or_else(|| td.attr("width").and_then(|w| parse_len(w, 14.0)));
                        let bg = td.attr("bgcolor").and_then(parse_color).or(row_bg);
                        let align = match td.attr("align").map(|a| a.to_ascii_lowercase()) {
                            Some(a) if a == "center" => Align::Center,
                            Some(a) if a == "right" => Align::Max,
                            Some(_) => Align::Min,
                            None => match get("text-align").map(str::trim) {
                                Some("center") => Align::Center,
                                Some("right") => Align::Max,
                                _ => cell_st.align,
                            },
                        };
                        cells.push(Cell { kids, width, colspan: td.attr("colspan").and_then(|c| c.parse().ok()).unwrap_or(1).clamp(1, 20), bg, align, pad: [cellpad; 4] });
                    }
                    if !cells.is_empty() {
                        rows.push(cells);
                    }
                }
                "table" => {} // a table straight in a table (broken markup): skip
                "caption" => {}
                _ => self.rows(e, st, cellpad, rows),
            }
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
    // trim spaces at the ends and drop paragraphs of nothing but white space
    while matches!(flow.last(), Some(Inline::Text { text, .. }) if text.trim().is_empty() && !text.contains('\u{a0}')) {
        flow.pop();
    }
    let has_content = flow.iter().any(|i| match i {
        Inline::Text { text, .. } => !text.trim().is_empty(),
        Inline::Image { .. } => true,
        Inline::Break => false,
    });
    if !has_content {
        let breaks = flow.iter().filter(|i| matches!(i, Inline::Break)).count();
        if breaks > 0 {
            out.push(Block::Space(14.0 * breaks.saturating_sub(1).max(1) as f32 * 1.2));
        }
        flow.clear();
        return;
    }
    if let Some(Inline::Text { text, .. }) = flow.first_mut() {
        *text = text.trim_start().to_string();
    }
    let text: String = flow.iter().filter_map(|i| if let Inline::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect();
    let rtl = st.rtl.unwrap_or_else(|| crate::bidi::starts_rtl(&text));
    let align = if rtl && st.align == Align::Min { Align::Max } else { st.align };
    out.push(Block::Flow { items: std::mem::take(flow), align, rtl });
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
        out.push(Block::Quote { kids: plain_lines(q) });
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
        let text = para.join(" ");
        let rtl = crate::bidi::starts_rtl(&text);
        out.push(Block::Flow { items, align: if rtl { Align::Max } else { Align::Min }, rtl });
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
        out.push(Block::Box { kids, bg: None, pad: [0.0, 0.0, 0.0, 12.0], margin: [2.0, 6.0], bar: Some(Color32::from_gray(0xcc)), width: None, align: Align::Min, border: None, radius: 0.0 });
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

// ------------------------------------------------------------------ drawing

pub struct View<'a> {
    pub images: &'a mut Images,
    pub show_images: bool,
    pub dark: bool,
    pub text: Color32,
    pub link: Color32,
    pub page_bg: Color32,
    /// `cid:` pictures: content id -> image key in `images`
    pub cid: &'a dyn Fn(&str) -> Option<String>,
    /// set when a link is clicked
    pub clicked: Option<String>,
    pub hovered: Option<String>,
    pub salt: egui::Id,
}

fn luminance(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

impl View<'_> {
    /// The text color to use: the mail's own, unless it would be hard to read on our
    /// background (dark theme without a background of the mail's own).
    fn color(&self, c: Option<Color32>, bg: Option<Color32>, link: bool) -> Color32 {
        let under = bg.unwrap_or(self.page_bg);
        let Some(c) = c else {
            if bg.is_some() {
                return if luminance(under) > 0.55 { Color32::from_gray(0x22) } else { Color32::from_gray(0xee) };
            }
            return if link { self.link } else { self.text };
        };
        if bg.is_none() && link && c == Color32::from_rgb(0x1a, 0x0d, 0xab) {
            return self.link;
        }
        let diff = (luminance(c) - luminance(under)).abs();
        if diff < 0.3 {
            // flip lightness, keep hue roughly
            if luminance(under) < 0.5 {
                let k = 0.75;
                return Color32::from_rgb(
                    (c.r() as f32 + (255.0 - c.r() as f32) * k) as u8,
                    (c.g() as f32 + (255.0 - c.g() as f32) * k) as u8,
                    (c.b() as f32 + (255.0 - c.b() as f32) * k) as u8,
                );
            } else {
                return Color32::from_rgb((c.r() as f32 * 0.35) as u8, (c.g() as f32 * 0.35) as u8, (c.b() as f32 * 0.35) as u8);
            }
        }
        c
    }

    fn format(&self, f: &Fmt, bg: Option<Color32>, link: bool) -> TextFormat {
        let family = if f.mono {
            FontFamily::Monospace
        } else if f.bold {
            FontFamily::Name("bold".into())
        } else {
            FontFamily::Proportional
        };
        let mut tf = TextFormat::simple(FontId::new(f.size, family), self.color(f.color, f.bg.or(bg), link));
        tf.italics = f.italic;
        if f.underline {
            tf.underline = Stroke::new(1.0, tf.color);
        }
        if f.strike {
            tf.strikethrough = Stroke::new(1.0, tf.color);
        }
        if let Some(b) = f.bg {
            tf.background = b;
        }
        if f.sup {
            tf.valign = Align::TOP;
        }
        tf.line_height = Some(f.size * 1.4);
        tf
    }

    pub fn blocks(&mut self, ui: &mut Ui, blocks: &[Block], bg: Option<Color32>) {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, b) in blocks.iter().enumerate() {
            ui.push_id(i, |ui| self.block(ui, b, bg));
        }
    }

    fn block(&mut self, ui: &mut Ui, b: &Block, bg: Option<Color32>) {
        match b {
            Block::Space(h) => {
                ui.add_space(*h);
            }
            Block::Rule => {
                ui.add_space(6.0);
                let w = ui.available_width();
                let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, Color32::from_gray(if self.dark { 0x55 } else { 0xdd }));
                ui.add_space(6.0);
            }
            Block::Flow { items, align, rtl } => self.flow(ui, items, *align, *rtl, bg),
            Block::Quote { kids } => {
                let id = self.salt.with(("quote", ui.id()));
                let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                let btn = egui::Button::new(egui::RichText::new("•••").size(11.0).color(self.text)).corner_radius(4.0).min_size(vec2(26.0, 12.0)).fill(if self.dark { Color32::from_gray(0x44) } else { Color32::from_gray(0xe8) });
                if ui.add(btn).tip(if open { "Hide expanded content" } else { "Show trimmed content" }).clicked() {
                    ui.data_mut(|d| d.insert_temp(id, !open));
                }
                if open {
                    self.blocks(ui, kids, bg);
                }
            }
            Block::Box { kids, bg: own, pad, margin, bar, width, align, border, radius } => {
                ui.add_space(margin[0]);
                let avail = ui.available_width();
                let w = width.map(|l| l.of(avail).min(avail)).unwrap_or(avail).max(10.0);
                let inner_bg = own.or(bg);
                let offset = match align {
                    Align::Center => (avail - w) / 2.0,
                    Align::Max => avail - w,
                    _ => 0.0,
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    if offset > 0.5 {
                        ui.add_space(offset);
                    }
                    ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                        ui.set_width(w);
                        let mut frame = egui::Frame::new().inner_margin(egui::Margin { left: (pad[3] + if bar.is_some() { 2.0 } else { 0.0 }) as i8, right: pad[1] as i8, top: pad[0] as i8, bottom: pad[2] as i8 }).corner_radius(*radius);
                        if let Some(c) = own {
                            frame = frame.fill(*c);
                        }
                        if let Some(c) = border {
                            frame = frame.stroke(Stroke::new(1.0, *c));
                        }
                        let r = frame.show(ui, |ui| {
                            ui.set_width((w - pad[1] - pad[3]).max(4.0));
                            self.blocks(ui, kids, inner_bg);
                        });
                        if let Some(c) = bar {
                            let rr = r.response.rect;
                            let col = if self.dark { Color32::from_gray(0x66) } else { *c };
                            ui.painter().rect_filled(Rect::from_min_max(rr.min, pos2(rr.min.x + 1.5, rr.max.y)), 0.0, col);
                        }
                    });
                });
                ui.add_space(margin[1]);
            }
            Block::Table { rows, width, align, bg: own, spacing } => self.table(ui, rows, *width, *align, *own, *spacing, bg),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn table(&mut self, ui: &mut Ui, rows: &[Vec<Cell>], width: Option<Len>, align: Align, own: Option<Color32>, spacing: f32, bg: Option<Color32>) {
        let avail = ui.available_width();
        let tw = width.map(|l| l.of(avail)).unwrap_or(avail).min(avail).max(20.0);
        let ncols = rows.iter().map(|r| r.iter().map(|c| c.colspan).sum::<usize>()).max().unwrap_or(1).max(1);
        // column widths from the first row that gives them
        let mut cols: Vec<Option<f32>> = vec![None; ncols];
        for r in rows {
            let mut ci = 0;
            for c in r {
                if c.colspan == 1 && ci < ncols && cols[ci].is_none() {
                    if let Some(l) = c.width {
                        cols[ci] = Some(l.of(tw));
                    }
                }
                ci += c.colspan;
            }
        }
        let inner = tw - spacing * (ncols as f32 + 1.0);
        let fixed: f32 = cols.iter().flatten().sum();
        let free = cols.iter().filter(|c| c.is_none()).count();
        let mut widths: Vec<f32> = if fixed > inner || free == 0 {
            let k = if fixed > 0.0 { inner / fixed } else { 1.0 };
            cols.iter().map(|c| c.map(|w| w * k).unwrap_or(0.0)).collect()
        } else {
            let each = (inner - fixed) / free as f32;
            cols.iter().map(|c| c.unwrap_or(each)).collect()
        };
        if widths.iter().sum::<f32>() < 1.0 {
            widths = vec![inner / ncols as f32; ncols];
        }
        let offset = match align {
            Align::Center => (avail - tw) / 2.0,
            Align::Max => avail - tw,
            _ => 0.0,
        };
        let table_bg = own.or(bg);
        let start = ui.cursor().min;
        let bg_idx = own.map(|_| ui.painter().add(egui::Shape::Noop));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(spacing);
            for (ri, r) in rows.iter().enumerate() {
                ui.push_id(ri, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.add_space(offset + spacing);
                        let mut ci = 0;
                        let mut placed: Vec<(egui::layers::ShapeIdx, Rect, Color32)> = vec![];
                        let mut row_h: f32 = 0.0;
                        for (k, c) in r.iter().enumerate() {
                            let span = c.colspan.min(ncols.saturating_sub(ci)).max(1);
                            let w: f32 = widths[ci.min(ncols - 1)..(ci + span).min(ncols)].iter().sum::<f32>() + spacing * (span as f32 - 1.0);
                            ci += span;
                            let w = w.max(4.0);
                            let idx = ui.painter().add(egui::Shape::Noop);
                            let cell_bg = c.bg.or(table_bg);
                            let resp = ui.push_id(k, |ui| {
                                ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(w);
                                    egui::Frame::new().inner_margin(egui::Margin { left: c.pad[3] as i8, right: c.pad[1] as i8, top: c.pad[0] as i8, bottom: c.pad[2] as i8 }).show(ui, |ui| {
                                        ui.set_width((w - c.pad[1] - c.pad[3]).max(2.0));
                                        let kids = align_kids(&c.kids, c.align);
                                        self.blocks(ui, &kids, cell_bg);
                                    });
                                })
                                .response
                            });
                            let rect = resp.inner.rect;
                            row_h = row_h.max(rect.height());
                            if let Some(cb) = c.bg {
                                placed.push((idx, rect, cb));
                            }
                            ui.add_space(spacing);
                        }
                        for (idx, rect, color) in placed {
                            let rr = Rect::from_min_size(rect.min, vec2(rect.width(), row_h));
                            ui.painter().set(idx, egui::epaint::RectShape::filled(rr, 0.0, color));
                        }
                    });
                });
                ui.add_space(spacing);
            }
        });
        if let (Some(idx), Some(c)) = (bg_idx, own) {
            let end = ui.min_rect().max.y.max(start.y);
            let r = Rect::from_min_max(pos2(start.x + offset, start.y), pos2(start.x + offset + tw, end));
            ui.painter().set(idx, egui::epaint::RectShape::filled(r, 0.0, c));
        }
    }

    fn flow(&mut self, ui: &mut Ui, items: &[Inline], align: Align, rtl: bool, bg: Option<Color32>) {
        let avail = ui.available_width().max(10.0);
        // right-to-left paragraph: one shaped galley (bidi runs in visual order)
        if rtl || items.iter().any(|i| matches!(i, Inline::Text { text, .. } if crate::bidi::has_rtl(text))) {
            let only_text = items.iter().all(|i| !matches!(i, Inline::Image { .. }));
            if only_text {
                self.rtl_flow(ui, items, align, rtl, bg, avail);
                return;
            }
        }
        // lines split at <br>
        let lines: Vec<&[Inline]> = items.split(|i| matches!(i, Inline::Break)).collect();
        for line in lines {
            if line.is_empty() {
                let size = items.iter().find_map(|i| if let Inline::Text { fmt, .. } = i { Some(fmt.size) } else { None }).unwrap_or(14.0);
                ui.add_space(size * 1.4);
                continue;
            }
            let layout = match align {
                Align::Center => egui::Layout::left_to_right(Align::Max).with_main_wrap(true).with_main_align(Align::Center),
                Align::Max => egui::Layout::left_to_right(Align::Max).with_main_wrap(true).with_main_align(Align::Max),
                _ => egui::Layout::left_to_right(Align::Max).with_main_wrap(true),
            };
            // centered text: one galley per line so egui can center it
            if align != Align::Min && line.iter().all(|i| matches!(i, Inline::Text { .. })) {
                let job = self.job(line, bg, avail, align);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                self.label_galley(ui, g, line, avail, align);
                continue;
            }
            ui.allocate_ui_with_layout(vec2(avail, 0.0), layout, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for (k, it) in line.iter().enumerate() {
                    match it {
                        Inline::Text { text, fmt, link } => {
                            let tf = self.format(fmt, bg, link.is_some());
                            let mut job = LayoutJob::single_section(text.clone(), tf);
                            job.wrap.max_width = avail;
                            let mut label = egui::Label::new(job).wrap();
                            if link.is_some() {
                                label = label.sense(Sense::click());
                            }
                            let r = ui.add(label);
                            if let Some(l) = link {
                                self.link_response(&r, l);
                            }
                        }
                        Inline::Image { src, w, h, link, alt } => {
                            ui.push_id(k, |ui| self.image(ui, src, *w, *h, link.as_deref(), alt, avail));
                        }
                        Inline::Break => {}
                    }
                }
            });
        }
    }

    fn link_response(&mut self, r: &egui::Response, l: &str) {
        if r.hovered() {
            r.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            self.hovered = Some(l.to_string());
        }
        if r.clicked() {
            self.clicked = Some(l.to_string());
        }
    }

    fn job(&self, line: &[Inline], bg: Option<Color32>, width: f32, align: Align) -> LayoutJob {
        let mut job = LayoutJob::default();
        for it in line {
            if let Inline::Text { text, fmt, link } = it {
                job.append(text, 0.0, self.format(fmt, bg, link.is_some()));
            }
        }
        job.wrap.max_width = width;
        job.halign = align;
        job
    }

    /// A paragraph drawn as one galley; links are found from where the pointer is.
    fn label_galley(&mut self, ui: &mut Ui, g: std::sync::Arc<egui::Galley>, line: &[Inline], avail: f32, align: Align) {
        let links: Vec<(usize, usize, String)> = {
            let mut pos = 0;
            let mut v = vec![];
            for it in line {
                if let Inline::Text { text, link, .. } = it {
                    let n = text.chars().count();
                    if let Some(l) = link {
                        v.push((pos, pos + n, l.clone()));
                    }
                    pos += n;
                }
            }
            v
        };
        let size = g.size();
        let (rect, resp) = ui.allocate_exact_size(vec2(avail, size.y), if links.is_empty() { Sense::hover() } else { Sense::click() });
        let x = match align {
            Align::Center => rect.center().x,
            Align::Max => rect.right(),
            _ => rect.left(),
        };
        let origin = pos2(x, rect.top());
        ui.painter().galley(origin, g.clone(), self.text);
        if !links.is_empty() {
            if let Some(p) = resp.hover_pos() {
                let c = g.cursor_from_pos(p - origin);
                let idx = c.index.0;
                if let Some((_, _, l)) = links.iter().find(|(a, b, _)| idx >= *a && idx < *b) {
                    let l = l.clone();
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    self.hovered = Some(l.clone());
                    if resp.clicked() {
                        self.clicked = Some(l);
                    }
                }
            }
        }
    }

    fn rtl_flow(&mut self, ui: &mut Ui, items: &[Inline], align: Align, rtl: bool, bg: Option<Color32>, avail: f32) {
        let lines: Vec<&[Inline]> = items.split(|i| matches!(i, Inline::Break)).collect();
        for line in lines {
            let text: String = line.iter().filter_map(|i| if let Inline::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect();
            if text.trim().is_empty() {
                ui.add_space(14.0 * 1.4);
                continue;
            }
            // every piece keeps its own look (bold, italics, link color) inside the mixed line
            let mut job = LayoutJob::default();
            let n_items = line.len();
            for (k, it) in line.iter().enumerate() {
                if let Inline::Text { text, fmt, link } = it {
                    let mut t = text.as_str();
                    if k == 0 {
                        t = t.trim_start();
                    }
                    if k + 1 == n_items {
                        t = t.trim_end();
                    }
                    job.append(t, 0.0, self.format(fmt, bg, link.is_some()));
                }
            }
            job.wrap.max_width = avail;
            let p = ui.painter().clone();
            let para_rtl = rtl || crate::bidi::starts_rtl(&text);
            let mut job = crate::bidi::fix_job_dir(&p, job, Some(para_rtl));
            if para_rtl {
                job.halign = Align::RIGHT;
            }
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let right = para_rtl;
            let al = if align == Align::Center { Align::Center } else if right { Align::Max } else { Align::Min };
            let link = line.iter().find_map(|i| if let Inline::Text { link: Some(l), .. } = i { Some(l.clone()) } else { None });
            let (rect, resp) = ui.allocate_exact_size(vec2(avail, g.size().y), if link.is_some() { Sense::click() } else { Sense::hover() });
            let x = match al {
                Align::Center => rect.center().x - g.size().x / 2.0,
                Align::Max => rect.right() - if g.job.halign == Align::RIGHT { 0.0 } else { g.size().x },
                _ => rect.left(),
            };
            ui.painter().galley(pos2(x, rect.top()), g, self.text);
            if let Some(l) = link {
                self.link_response(&resp, &l);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn image(&mut self, ui: &mut Ui, src: &str, w: Option<Len>, h: Option<f32>, link: Option<&str>, alt: &str, avail: f32) {
        let key = if let Some(cid) = src.strip_prefix("cid:") {
            (self.cid)(cid)
        } else if src.starts_with("http") {
            self.show_images.then(|| src.to_string())
        } else if src.starts_with("data:") {
            Some(src.to_string())
        } else {
            None
        };
        let want_w = w.map(|l| l.of(avail));
        let tex = key.as_deref().and_then(|k| self.images.get(k));
        let size = match (&tex, want_w, h) {
            (_, Some(w), Some(h)) => vec2(w, h),
            (Some((_, s)), Some(w), None) => vec2(w, w * s.y / s.x.max(1.0)),
            (Some((_, s)), None, Some(h)) => vec2(h * s.x / s.y.max(1.0), h),
            (Some((_, s)), None, None) => *s,
            (None, Some(w), None) => vec2(w, 0.0),
            (None, None, Some(h)) => vec2(h, h),
            (None, None, None) => vec2(0.0, 0.0),
        };
        if size.x < 1.0 && tex.is_none() && key.is_none() {
            if !alt.is_empty() {
                let r = ui.add(egui::Label::new(crate::bidi::wt(ui, egui::RichText::new(alt).color(self.text).size(13.0))).sense(if link.is_some() { Sense::click() } else { Sense::hover() }));
                if let Some(l) = link {
                    self.link_response(&r, l);
                }
            }
            return;
        }
        // shrink to fit
        let k = if size.x > avail { avail / size.x } else { 1.0 };
        let size = size * k;
        let (rect, resp) = ui.allocate_exact_size(size, if link.is_some() { Sense::click() } else { Sense::hover() });
        match tex {
            Some((t, _)) => {
                egui::Image::new((t.id(), size)).paint_at(ui, rect);
            }
            None => {
                if key.is_none() && !alt.is_empty() && size.y >= 14.0 {
                    crate::bidi::text(ui.painter(), rect.left_center(), egui::Align2::LEFT_CENTER, alt, FontId::proportional(12.0), Color32::GRAY);
                }
            }
        }
        if let Some(l) = link {
            self.link_response(&resp, l);
        }
    }
}

/// Cells align their paragraphs: apply the cell's alignment to paragraphs that didn't set one.
fn align_kids(kids: &[Block], align: Align) -> Vec<Block> {
    if align == Align::Min {
        return kids.to_vec();
    }
    kids.iter()
        .map(|b| match b {
            Block::Flow { items, align: Align::Min, rtl: false } => Block::Flow { items: items.clone(), align, rtl: false },
            Block::Table { rows, width, align: Align::Min, bg, spacing } => Block::Table { rows: rows.clone(), width: *width, align, bg: *bg, spacing: *spacing },
            Block::Box { kids, bg, pad, margin, bar, width, align: Align::Min, border, radius } => Block::Box { kids: align_kids(kids, align), bg: *bg, pad: *pad, margin: *margin, bar: *bar, width: *width, align, border: *border, radius: *radius },
            other => other.clone(),
        })
        .collect()
}

/// Whole-message text, for searching or copying.
pub fn plain_text_of(blocks: &[Block]) -> String {
    let mut s = String::new();
    for b in blocks {
        match b {
            Block::Flow { items, .. } => {
                for i in items {
                    match i {
                        Inline::Text { text, .. } => s.push_str(text),
                        Inline::Break => s.push('\n'),
                        _ => {}
                    }
                }
                s.push('\n');
            }
            Block::Box { kids, .. } | Block::Quote { kids } => s.push_str(&plain_text_of(kids)),
            Block::Table { rows, .. } => {
                for r in rows {
                    for c in r {
                        s.push_str(&plain_text_of(&c.kids));
                    }
                }
            }
            _ => {}
        }
    }
    s
}
