//! What the values in a mail's styles mean: lengths, colors, fonts, backgrounds.

use egui::{Align, Color32, ColorImage, Vec2, vec2};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Px(f32),
    Pct(f32),
    /// `calc(100% - 20px)`: pixels, percent
    Sum(f32, f32),
}

impl Len {
    pub const ZERO: Len = Len::Px(0.0);
    /// Pixels, when what a percentage is of isn't known.
    pub fn px(self) -> f32 {
        match self {
            Len::Px(p) | Len::Sum(p, _) => p,
            Len::Pct(_) => 0.0,
        }
    }
    pub fn of(self, avail: f32) -> f32 {
        match self {
            Len::Px(p) => p,
            Len::Pct(p) => avail * p / 100.0,
            Len::Sum(a, p) => a + avail * p / 100.0,
        }
    }
    /// Not below nothing: for paddings, and margins, which Gmail doesn't let go below it either.
    pub fn positive(self) -> Len {
        match self {
            Len::Px(p) => Len::Px(p.max(0.0)),
            Len::Pct(p) => Len::Pct(p.max(0.0)),
            sum => sum,
        }
    }
    pub fn is_zero(self) -> bool {
        matches!(self, Len::Px(p) | Len::Pct(p) if p == 0.0)
    }
}

/// Splits at `at`, but not inside brackets or quotes: `1px solid rgb(1, 2, 3)`.
fn split(s: &str, at: impl Fn(char) -> bool) -> Vec<&str> {
    let mut out = vec![];
    let (mut start, mut depth, mut quote) = (0, 0, None);
    for (i, c) in s.char_indices() {
        match (c, quote) {
            (c, Some(q)) => {
                if c == q {
                    quote = None;
                }
            }
            ('"' | '\'', _) => quote = Some(c),
            ('(', _) => depth += 1,
            (')', _) => depth -= 1,
            (c, _) if depth <= 0 && at(c) => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

pub fn tokens(s: &str) -> Vec<&str> {
    split(s, char::is_whitespace).into_iter().filter(|t| !t.is_empty()).collect()
}

pub fn commas(s: &str) -> Vec<&str> {
    split(s, |c| c == ',').into_iter().map(str::trim).collect()
}

// ------------------------------------------------------------------ colors

const NAMES: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4), ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a), ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
    ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c), ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b), ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b), ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xadff2f),
    ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c), ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a), ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6), ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5), ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000),
    ("olivedrab", 0x6b8e23), ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb), ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072), ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d), ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8), ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3),
    ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
];

fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f32| {
        let k = (n + h.rem_euclid(360.0) / 30.0) % 12.0;
        (l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0
    })
}

/// A color as it's written, also one that can't be seen.
fn any_color(s: &str) -> Option<Color32> {
    let s = s.trim().trim_end_matches(',').to_ascii_lowercase();
    let s = s.as_str();
    // ("ff0000" without its "#" works in the old attributes)
    let hex = s.strip_prefix('#').or((s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s));
    if let Some(h) = hex {
        let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        let two = |i: usize| d[i] * 16 + d[i + 1];
        return match d.len() {
            3 => Some(Color32::from_rgb(d[0] * 17, d[1] * 17, d[2] * 17)),
            4 => Some(Color32::from_rgba_unmultiplied(d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17)),
            6 => Some(Color32::from_rgb(two(0), two(2), two(4))),
            8 => Some(Color32::from_rgba_unmultiplied(two(0), two(2), two(4), two(6))),
            _ => None,
        };
    }
    let round = s.starts_with("rgb");
    if round || s.starts_with("hsl") {
        let inner = s.split_once('(')?.1.trim_end_matches(')');
        let n: Vec<f32> = inner
            .split([',', ' ', '/'])
            .filter(|x| !x.is_empty())
            .enumerate()
            .filter_map(|(i, x)| match x.strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok().map(|v| if i == 3 || !round { v / 100.0 } else { v * 2.55 }),
                None => x.trim_end_matches("deg").parse().ok(),
            })
            .collect();
        if n.len() < 3 {
            return None;
        }
        let c = if round { [n[0], n[1], n[2]] } else { hsl(n[0], n[1].clamp(0.0, 1.0), n[2].clamp(0.0, 1.0)) }.map(|v| v.round().clamp(0.0, 255.0) as u8);
        let a = n.get(3).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        return Some(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (a * 255.0).round() as u8));
    }
    if s == "transparent" {
        return Some(Color32::TRANSPARENT);
    }
    let hex = NAMES.binary_search_by_key(&s, |n| n.0).ok().map(|i| NAMES[i].1)?;
    Some(Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8))
}

/// A color. None also for one that can't be seen.
pub fn parse_color(s: &str) -> Option<Color32> {
    any_color(s).filter(|c| c.a() > 8)
}

/// The color of a line: a see-through one takes room, but isn't drawn in the text's color.
pub fn line_color(v: &str) -> Option<Color32> {
    any_color(v).map(|c| if c.a() > 0 { c } else { Color32::TRANSPARENT })
}

// ------------------------------------------------------------------ lengths

/// (`vw` is taken of a window as wide as `html::SCREEN`)
const UNITS: [(&str, f32); 14] = [("px", 1.0), ("pt", 4.0 / 3.0), ("pc", 16.0), ("rem", 16.0), ("vmin", 8.0), ("vmax", 14.0), ("vw", 14.0), ("vh", 8.0), ("in", 96.0), ("cm", 37.8), ("mm", 3.78), ("em", 0.0), ("ex", 0.0), ("ch", 0.0)];

/// A number with its unit. The flag: it has none.
fn number(s: &str, em: f32) -> Option<(Len, bool)> {
    let n = |p: &str| p.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    if let Some(p) = s.strip_suffix('%') {
        return Some((Len::Pct(n(p)?), false));
    }
    for (unit, k) in UNITS {
        if let Some(p) = s.strip_suffix(unit) {
            let k = match unit {
                "em" => em,
                "ex" | "ch" => em * 0.5,
                _ => k,
            };
            return Some((Len::Px(n(p)? * k), false));
        }
    }
    Some((Len::Px(n(s)?), true))
}

pub fn parse_len(s: &str, em: f32) -> Option<Len> {
    let s = s.trim().to_ascii_lowercase();
    if s.starts_with("calc(") || s.starts_with("-webkit-calc(") {
        let (px, pct, _) = Calc { s: s[s.find('(')?..].as_bytes(), i: 0, em }.product()?;
        return Some(if pct == 0.0 { Len::Px(px) } else if px == 0.0 { Len::Pct(pct) } else { Len::Sum(px, pct) });
    }
    number(&s, em).map(|n| n.0)
}

/// `calc()`: every value is (pixels, percent, it's a plain number).
struct Calc<'a> {
    s: &'a [u8],
    i: usize,
    em: f32,
}

type Value = (f32, f32, bool);

impl Calc<'_> {
    fn next(&mut self) -> Option<u8> {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }

    fn sum(&mut self) -> Option<Value> {
        let mut a = self.product()?;
        while let Some(op @ (b'+' | b'-')) = self.next() {
            self.i += 1;
            let b = self.product()?;
            let k = if op == b'+' { 1.0 } else { -1.0 };
            a = (a.0 + b.0 * k, a.1 + b.1 * k, a.2 && b.2);
        }
        Some(a)
    }

    fn product(&mut self) -> Option<Value> {
        let mut a = self.one()?;
        while let Some(op @ (b'*' | b'/')) = self.next() {
            self.i += 1;
            let b = self.one()?;
            a = match op {
                b'*' if b.2 => (a.0 * b.0, a.1 * b.0, a.2),
                b'*' if a.2 => (b.0 * a.0, b.1 * a.0, b.2),
                b'/' if b.2 && b.0 != 0.0 => (a.0 / b.0, a.1 / b.0, a.2),
                _ => return None,
            };
        }
        Some(a)
    }

    fn one(&mut self) -> Option<Value> {
        if self.next()? == b'(' {
            self.i += 1;
            let v = self.sum()?;
            (self.next()? == b')').then_some(())?;
            self.i += 1;
            return Some(v);
        }
        let from = self.i;
        if matches!(self.s[from], b'+' | b'-') {
            self.i += 1;
        }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'%')) {
            self.i += 1;
        }
        let word = std::str::from_utf8(&self.s[from..self.i]).ok()?;
        if word == "calc" {
            return self.one();
        }
        let (l, plain) = number(word, self.em)?;
        Some(match l {
            Len::Px(p) => (p, 0.0, plain),
            Len::Pct(p) => (0.0, p, false),
            Len::Sum(a, b) => (a, b, false),
        })
    }
}

/// Whether browsers take this value in a style at all. One they don't (`padding: 10` without a
/// unit, a color without its "#", or anything else that's wrong) is as if it wasn't there, and what
/// was said before holds.
pub fn valid(name: &str, value: &str) -> bool {
    let v = value.trim().to_ascii_lowercase();
    let t = tokens(&v);
    if t.is_empty() {
        return false;
    }
    if v.contains("var(") || t.len() == 1 && matches!(t[0], "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
        return true;
    }
    // (functions aren't looked into)
    let size = |t: &str| t.contains('(') || number(t, 10.0).is_some_and(|(l, bare)| !bare || l == Len::ZERO);
    let room = |t: &str| size(t) && !t.starts_with('-');
    let line = |t: &str| room(t) || matches!(t, "thin" | "medium" | "thick");
    let style = |t: &str| matches!(t, "none" | "hidden" | "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset");
    let system = |t: &str| t == "currentcolor" || ["text", "window", "face", "canvas", "field", "border", "highlight", "background", "menu", "shadow", "scrollbar", "caption", "workspace", "frame"].iter().any(|e| t.ends_with(e));
    let color = |t: &str| t.contains('(') || any_color(t).is_some() && (t.starts_with('#') || NAMES.iter().any(|n| n.0 == t) || t == "transparent") || system(t);
    let all = |most: usize, f: &dyn Fn(&str) -> bool| t.len() <= most && t.iter().all(|t| f(t));
    if let Some(what) = name.strip_prefix("border") {
        return match what {
            "-collapse" => all(1, &|t| matches!(t, "collapse" | "separate")),
            "-spacing" => all(2, &room),
            w if w.starts_with("-image") => true,
            w if w.ends_with("radius") => t.iter().all(|t| t.split('/').all(|p| p.is_empty() || room(p))),
            w if w.ends_with("-width") => all(4, &line),
            w if w.ends_with("-style") => all(4, &style),
            w if w.ends_with("-color") => all(4, &color),
            _ => all(3, &|t| line(t) || style(t) || color(t)),
        };
    }
    let own = |t: &str| room(t) || matches!(t, "auto" | "none" | "stretch") || t.contains("content") || t.contains("available");
    match name {
        "padding" => all(4, &room),
        "margin" => all(4, &|t| size(t) || t == "auto"),
        n if n.starts_with("padding-") => all(2, &room),
        n if n.starts_with("margin-") => all(2, &|t| size(t) || t == "auto"),
        "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" | "flex-basis" => all(1, &own),
        "gap" | "column-gap" | "row-gap" => all(2, &|t| room(t) || t == "normal"),
        "letter-spacing" => all(1, &|t| size(t) || t == "normal"),
        "text-indent" => all(3, &|t| size(t) || matches!(t, "hanging" | "each-line")),
        "font-size" => all(1, &|t| room(t) || t.ends_with("small") || t.ends_with("large") || matches!(t, "medium" | "smaller" | "larger" | "math")),
        "vertical-align" => all(1, &|t| size(t) || matches!(t, "baseline" | "sub" | "super" | "top" | "text-top" | "middle" | "bottom" | "text-bottom" | "-webkit-baseline-middle")),
        "color" | "background-color" => all(1, &color),
        "background" => commas(&v).into_iter().flat_map(tokens).flat_map(|t| if t.contains('(') { vec![t] } else { t.split('/').filter(|p| !p.is_empty()).collect() }).all(|t| {
            size(t) || color(t) || matches!(t, "none" | "auto" | "cover" | "contain" | "left" | "right" | "top" | "bottom" | "center" | "scroll" | "fixed" | "local" | "round" | "space" | "text") || t.contains("repeat") || t.ends_with("-box")
        }),
        _ => true,
    }
}

pub fn px(s: &str, em: f32) -> Option<f32> {
    match parse_len(s, em)? {
        Len::Px(p) => Some(p),
        _ => None,
    }
}

/// 1 to 4 values -> top, right, bottom, left
pub fn four<T: Copy>(s: &str, f: impl Fn(&str) -> T) -> Option<[T; 4]> {
    let v: Vec<T> = tokens(s).into_iter().map(f).collect();
    Some(match v.len() {
        0 => return None,
        1 => [v[0]; 4],
        2 => [v[0], v[1], v[0], v[1]],
        3 => [v[0], v[1], v[2], v[1]],
        _ => [v[0], v[1], v[2], v[3]],
    })
}

pub fn side(name: &str) -> Option<usize> {
    ["top", "right", "bottom", "left"].iter().position(|s| *s == name)
}

// ------------------------------------------------------------------ text

pub fn font_size(v: &str, parent: f32) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let k = match v.as_str() {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" | "initial" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        "smaller" => parent * 0.83,
        "larger" => parent * 1.2,
        v => parse_len(v, parent)?.of(parent),
    };
    Some(k.clamp(0.0, 80.0))
}

/// `<font size=1..7>`
pub fn html_font_size(v: &str) -> Option<f32> {
    let v = v.trim();
    let n: i32 = v.trim_start_matches('+').parse().ok()?;
    let n = if v.starts_with(['+', '-']) { 3 + n } else { n };
    Some([10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0][n.clamp(1, 7) as usize - 1])
}

/// How bold; `around` is how bold the text around it is.
pub fn weight(v: &str, around: u16) -> Option<u16> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "normal" | "initial" => 400,
        "bold" => 700,
        "bolder" => bolder(around),
        "lighter" => match around {
            0..550 => 100,
            550..750 => 400,
            _ => 700,
        },
        v => v.parse::<f32>().ok().filter(|w| (1.0..=1000.0).contains(w))? as u16,
    })
}

pub fn bolder(around: u16) -> u16 {
    match around {
        0..350 => 400,
        350..550 => 700,
        w => w.max(900),
    }
}

pub fn html_align(a: &str) -> Option<Align> {
    match a.trim().to_ascii_lowercase().as_str() {
        "center" | "middle" => Some(Align::Center),
        "right" => Some(Align::Max),
        "left" | "justify" => Some(Align::Min),
        _ => None,
    }
}

// ------------------------------------------------------------------ backgrounds

/// A picture behind a box.
#[derive(Clone, Debug)]
pub struct Back {
    pub what: Fill,
    pub size: Size,
    pub pos: [Len; 2],
    /// whether it's repeated to the side, and down
    pub repeat: [bool; 2],
}

#[derive(Clone, Debug)]
pub enum Fill {
    Picture(String),
    Gradient(Arc<Gradient>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Cover,
    Contain,
    /// its own size where nothing is given
    Of(Option<Len>, Option<Len>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// degrees, from the bottom to the top and on clockwise
    Angle(f32),
    /// to a corner: right, down (1 or -1)
    Corner(f32, f32),
    /// from the middle; round, or as wide as the box; how far it reaches
    Round { circle: bool, near: bool, at: [Len; 2], size: Option<[Len; 2]> },
}

#[derive(Debug, PartialEq)]
pub struct Gradient {
    shape: Shape,
    /// a color, and where it's reached
    stops: Vec<(Color32, Option<Len>)>,
    repeating: bool,
    /// its text: what a finished picture of it is kept under
    pub name: String,
}

impl Gradient {
    fn parse(v: &str) -> Option<Gradient> {
        let v = v.trim();
        let (kind, inner) = v.split_once('(')?;
        let inner = inner.strip_suffix(')').unwrap_or(inner);
        let kind = kind.to_ascii_lowercase();
        let old = kind.starts_with("-webkit-") || kind.starts_with("-moz-") || kind.starts_with("-o-") || kind.starts_with("-ms-");
        let mut parts = commas(inner);
        let first = parts.first()?.to_ascii_lowercase();
        let words = tokens(&first);
        let mut shape = if kind.ends_with("linear-gradient") { Shape::Angle(180.0) } else if kind.ends_with("radial-gradient") { Shape::Round { circle: false, near: false, at: [Len::Pct(50.0); 2], size: None } } else { return None };
        let mut own = false;
        if let Shape::Round { circle, near, at, size } = &mut shape {
            let end = words.iter().position(|w| *w == "at").unwrap_or(words.len());
            let lens: Vec<Len> = words[..end].iter().filter_map(|w| parse_len(w, 16.0)).collect();
            if words.first().is_some_and(|w| any_color(w).is_none()) {
                own = true;
                *circle = words.contains(&"circle") || lens.len() == 1;
                *near = words[..end].iter().any(|w| w.starts_with("closest"));
                *size = match lens[..] {
                    [r] => Some([r, r]),
                    [x, y, ..] => Some([x, y]),
                    _ => None,
                };
                if end < words.len() {
                    *at = position(&words[end + 1..]);
                }
            }
        } else if words.first() == Some(&"to") || words.iter().all(|w| matches!(*w, "left" | "right" | "top" | "bottom")) {
            own = true;
            // the old way of writing it names where it starts
            let k = if old || words[0] != "to" { -1.0 } else { 1.0 };
            let x = k * (words.contains(&"right") as i32 - words.contains(&"left") as i32) as f32;
            let y = k * (words.contains(&"bottom") as i32 - words.contains(&"top") as i32) as f32;
            shape = match (x, y) {
                (0.0, y) => Shape::Angle(if y < 0.0 { 0.0 } else { 180.0 }),
                (x, 0.0) => Shape::Angle(if x < 0.0 { 270.0 } else { 90.0 }),
                (x, y) => Shape::Corner(x, y),
            };
        } else if let Some(a) = angle(&first) {
            own = true;
            shape = Shape::Angle(if old { 90.0 - a } else { a });
        }
        if own {
            parts.remove(0);
        }
        let mut stops = vec![];
        for p in parts {
            let t = tokens(p);
            let Some((c, at)) = t.split_first() else { continue };
            let Some(c) = any_color(c) else {
                continue; // (a hint where the middle is)
            };
            stops.push((c, at.first().and_then(|a| parse_len(a, 16.0))));
            if let Some(end) = at.get(1).and_then(|a| parse_len(a, 16.0)) {
                stops.push((c, Some(end)));
            }
        }
        (!stops.is_empty()).then(|| Gradient { shape, stops, repeating: kind.contains("repeating"), name: v.to_string() })
    }

    /// The color it is on the whole, for what's written on it. None: it can hardly be seen.
    pub fn tone(&self) -> Option<Color32> {
        let n = self.stops.len() as u32;
        let sum = self.stops.iter().fold([0u32; 4], |mut a, (c, _)| {
            a.iter_mut().zip(c.to_array()).for_each(|(a, c)| *a += c as u32);
            a
        });
        let [r, g, b, a] = sum.map(|v| v / n);
        if a < 128 {
            return None;
        }
        Some(Color32::from_rgb((r * 255 / a) as u8, (g * 255 / a) as u8, (b * 255 / a) as u8))
    }

    /// One color all over?
    pub fn flat(&self) -> Option<Color32> {
        self.stops.iter().all(|s| s.0 == self.stops[0].0).then_some(self.stops[0].0)
    }

    /// A picture of it for a box of this size.
    pub fn draw(&self, size: Vec2) -> ColorImage {
        // (smooth ones can be drawn small and stretched)
        let steps = self.stops.windows(2).any(|s| s[0].0 != s[1].0 && s[1].1.is_some() && s[0].1 == s[1].1);
        let most = if steps || self.repeating { 1024.0 } else { 160.0 };
        let (w, h) = ((size.x.clamp(1.0, most)) as usize, (size.y.clamp(1.0, most)) as usize);
        let (cx, cy) = (size.x / 2.0, size.y / 2.0);
        let line = |dx: f32, dy: f32| {
            let long = ((size.x * dx).abs() + (size.y * dy).abs()).max(0.001);
            (dx, dy, long)
        };
        // how far along a point is, and how long the whole way is
        let (way, long): (Box<dyn Fn(f32, f32) -> f32>, f32) = match self.shape {
            Shape::Angle(a) => {
                let a = a.to_radians();
                let (dx, dy, long) = line(a.sin(), -a.cos());
                (Box::new(move |x, y| ((x - cx) * dx + (y - cy) * dy) / long + 0.5), long)
            }
            Shape::Corner(x, y) => {
                // (the middle color goes through the two other corners)
                let d = vec2(x * size.y, y * size.x).normalized();
                let (dx, dy, long) = line(d.x, d.y);
                (Box::new(move |x, y| ((x - cx) * dx + (y - cy) * dy) / long + 0.5), long)
            }
            Shape::Round { circle, near, at, size: given } => {
                let (x0, y0) = (at[0].of(size.x), at[1].of(size.y));
                let (fx, fy) = (x0.max(size.x - x0), y0.max(size.y - y0));
                let (nx, ny) = (x0.min(size.x - x0), y0.min(size.y - y0));
                let (rx, ry) = match given {
                    Some([a, b]) => (a.of(size.x), b.of(size.y)),
                    None => match (circle, near) {
                        (true, true) => (nx.min(ny), nx.min(ny)),
                        (true, false) => (fx.hypot(fy), fx.hypot(fy)),
                        (false, true) => (nx, ny),
                        (false, false) => (fx * std::f32::consts::SQRT_2, fy * std::f32::consts::SQRT_2),
                    },
                };
                let (rx, ry) = (rx.max(0.01), ry.max(0.01));
                (Box::new(move |x, y| ((x - x0) / rx).hypot((y - y0) / ry)), rx)
            }
        };
        let stops = self.places(long);
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                px.push(at(&stops, way((x as f32 + 0.5) * size.x / w as f32, (y as f32 + 0.5) * size.y / h as f32), self.repeating));
            }
        }
        ColorImage::new([w, h], px)
    }

    /// Where every color is reached, from 0 to 1.
    fn places(&self, long: f32) -> Vec<(f32, Color32)> {
        let n = self.stops.len();
        let mut at: Vec<Option<f32>> = self.stops.iter().map(|s| s.1.map(|l| l.of(long) / long)).collect();
        at[0] = at[0].or(Some(0.0));
        at[n - 1] = at[n - 1].or(Some(1.0));
        let mut out: Vec<(f32, Color32)> = vec![];
        for i in 0..n {
            let v = at[i].unwrap_or_else(|| {
                let next = (i..n).find(|k| at[*k].is_some()).unwrap();
                let (from, to) = (out[i - 1].0, at[next].unwrap());
                from + (to - from) / (next - i + 1) as f32
            });
            // (never before the one in front of it)
            out.push((out.last().map_or(v, |l| v.max(l.0)), self.stops[i].0));
        }
        out
    }
}

fn at(stops: &[(f32, Color32)], t: f32, repeating: bool) -> Color32 {
    let (first, last) = (stops[0], stops[stops.len() - 1]);
    let t = if repeating && last.0 > first.0 { first.0 + (t - first.0).rem_euclid(last.0 - first.0) } else { t };
    let Some(i) = stops.iter().position(|s| t < s.0) else { return last.1 };
    if i == 0 {
        return first.1;
    }
    let (a, b) = (stops[i - 1], stops[i]);
    let k = (t - a.0) / (b.0 - a.0).max(1e-6);
    // (colors here have their transparency worked in already, as mixing them needs it)
    let (x, y) = (a.1.to_array(), b.1.to_array());
    let c: [u8; 4] = std::array::from_fn(|i| (x[i] as f32 + (y[i] as f32 - x[i] as f32) * k).round() as u8);
    Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3])
}

fn angle(s: &str) -> Option<f32> {
    let n = |p: &str| p.trim().parse::<f32>().ok();
    if let Some(p) = s.strip_suffix("deg") {
        n(p)
    } else if let Some(p) = s.strip_suffix("grad") {
        n(p).map(|v| v * 0.9)
    } else if let Some(p) = s.strip_suffix("turn") {
        n(p).map(|v| v * 360.0)
    } else {
        s.strip_suffix("rad").and_then(n).map(f32::to_degrees)
    }
}

/// `background-position`: "left top", "center", "right 10px", "50% 20px".
fn position(words: &[&str]) -> [Len; 2] {
    let one = |w: &str| match w {
        "left" | "top" => Len::Pct(0.0),
        "right" | "bottom" => Len::Pct(100.0),
        "center" => Len::Pct(50.0),
        w => parse_len(w, 16.0).unwrap_or(Len::Pct(0.0)),
    };
    let down = |w: &&str| matches!(*w, "top" | "bottom");
    match words {
        [] => [Len::Pct(0.0); 2],
        [w] => if down(w) { [Len::Pct(50.0), one(w)] } else { [one(w), Len::Pct(50.0)] },
        // "top center"
        [a, b] => if down(a) || matches!(*b, "left" | "right") { [one(b), one(a)] } else { [one(a), one(b)] },
        // "right 10px top 20px": so far from there
        w => {
            let mut at = [Len::Pct(50.0); 2];
            for (i, k) in w.iter().enumerate() {
                let far = matches!(*k, "right" | "bottom");
                if !far && !matches!(*k, "left" | "top") {
                    continue;
                }
                at[down(k) as usize] = match (w.get(i + 1).and_then(|n| parse_len(n, 16.0)), far) {
                    (None, _) => one(k),
                    (Some(l), false) => l,
                    (Some(Len::Px(p)), true) => Len::Sum(-p, 100.0),
                    (Some(Len::Pct(p)), true) => Len::Pct(100.0 - p),
                    (Some(Len::Sum(a, p)), true) => Len::Sum(-a, 100.0 - p),
                };
            }
            at
        }
    }
}

fn size(words: &[&str]) -> Size {
    let one = |w: &&str| parse_len(w, 16.0);
    match words {
        ["cover", ..] => Size::Cover,
        ["contain", ..] => Size::Contain,
        [w] => Size::Of(one(w), None),
        [w, h, ..] => Size::Of(one(w), one(h)),
        [] => Size::Of(None, None),
    }
}

fn repeat(words: &[&str]) -> [bool; 2] {
    let one = |w: &str| w != "no-repeat";
    match words {
        ["repeat-x", ..] => [true, false],
        ["repeat-y", ..] => [false, true],
        [w] => [one(w); 2],
        [a, b, ..] => [one(a), one(b)],
        [] => [true; 2],
    }
}

/// What a style says about a box's background so far.
#[derive(Default)]
pub struct Backs {
    pub list: Vec<Back>,
    size: Option<Vec<Size>>,
    pos: Option<Vec<[Len; 2]>>,
    repeat: Option<Vec<[bool; 2]>>,
}

impl Backs {
    /// A picture that's named in an old attribute.
    pub fn attr(url: &str) -> Backs {
        let list = if url.trim().is_empty() { vec![] } else { vec![Back { what: Fill::Picture(url.trim().to_string()), size: Size::Of(None, None), pos: [Len::Pct(0.0); 2], repeat: [true; 2] }] };
        Backs { list, ..Default::default() }
    }

    /// `background`: everything at once. Returns its color.
    pub fn all(&mut self, v: &str) -> Option<Color32> {
        *self = Backs::default();
        let mut color = None;
        for layer in commas(v) {
            let mut b = Back { what: Fill::Picture(String::new()), size: Size::Of(None, None), pos: [Len::Pct(0.0); 2], repeat: [true; 2] };
            let (mut found, mut pos, mut sizes, mut rep, mut slash) = (false, vec![], vec![], vec![], false);
            for t in tokens(layer) {
                if let Some(w) = what(t) {
                    b.what = w;
                    found = true;
                    continue;
                }
                let low = t.to_ascii_lowercase();
                match low.as_str() {
                    "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "round" | "space" => {
                        rep.push(t);
                        continue;
                    }
                    "none" | "scroll" | "fixed" | "local" | "border-box" | "padding-box" | "content-box" => continue,
                    _ => {}
                }
                if let Some(c) = any_color(t) {
                    color = Some(c);
                    continue;
                }
                // "center / cover"
                for (i, part) in t.split('/').enumerate() {
                    slash |= i > 0;
                    if !part.is_empty() {
                        if slash { sizes.push(part) } else { pos.push(part) }
                    }
                }
            }
            if found {
                b.pos = position(&pos.iter().map(|p| &p[..]).collect::<Vec<_>>());
                b.size = size(&sizes);
                b.repeat = repeat(&rep);
                self.list.push(b);
            }
        }
        color.filter(|c| c.a() > 8)
    }

    pub fn images(&mut self, v: &str) {
        self.list = commas(v).into_iter().filter_map(what).map(|what| Back { what, size: Size::Of(None, None), pos: [Len::Pct(0.0); 2], repeat: [true; 2] }).collect();
    }

    pub fn size(&mut self, v: &str) {
        self.size = Some(commas(&v.to_ascii_lowercase()).iter().map(|v| size(&tokens(v))).collect());
    }

    pub fn position(&mut self, v: &str) {
        self.pos = Some(commas(&v.to_ascii_lowercase()).iter().map(|v| position(&tokens(v))).collect());
    }

    pub fn repeat(&mut self, v: &str) {
        self.repeat = Some(commas(&v.to_ascii_lowercase()).iter().map(|v| repeat(&tokens(v))).collect());
    }

    /// The pictures, the one on top first.
    pub fn done(self) -> Vec<Back> {
        let mut list = self.list;
        for (i, b) in list.iter_mut().enumerate() {
            if let Some(s) = self.size.as_ref().and_then(|s| s.get(i % s.len().max(1))) {
                b.size = *s;
            }
            if let Some(p) = self.pos.as_ref().and_then(|p| p.get(i % p.len().max(1))) {
                b.pos = *p;
            }
            if let Some(r) = self.repeat.as_ref().and_then(|r| r.get(i % r.len().max(1))) {
                b.repeat = *r;
            }
        }
        list
    }
}

fn what(t: &str) -> Option<Fill> {
    let low = t.get(..4).unwrap_or("").to_ascii_lowercase();
    if low == "url(" {
        let url = t[4..].trim_end_matches(')').trim().trim_matches(['"', '\'']).trim();
        return (!url.is_empty()).then(|| Fill::Picture(url.to_string()));
    }
    if t.contains("gradient(") {
        return Gradient::parse(t).map(|g| Fill::Gradient(Arc::new(g)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        for (s, l) in [("12px", Len::Px(12.0)), ("1.5em", Len::Px(15.0)), ("50%", Len::Pct(50.0)), ("12pt", Len::Px(16.0)), ("2rem", Len::Px(32.0)), ("0", Len::Px(0.0)), ("100vw", Len::Px(1400.0)), (" .5IN ", Len::Px(48.0)), ("1ex", Len::Px(5.0))] {
            assert_eq!(parse_len(s, 10.0), Some(l), "{s}");
        }
        assert_eq!(parse_len("calc(100% - 20px)", 10.0), Some(Len::Sum(-20.0, 100.0)));
        assert_eq!(parse_len("calc(100% - 20px)", 10.0).unwrap().of(300.0), 280.0);
        assert_eq!(parse_len("calc((480px - 100%) * 2)", 10.0), Some(Len::Sum(960.0, -200.0)));
        assert_eq!(parse_len("calc(1em + 2 * (3px + 4px)/2)", 10.0), Some(Len::Px(17.0)));
        assert_eq!(parse_len("calc(33% * 2)", 10.0), Some(Len::Pct(66.0)));
        for bad in ["auto", "", "px", "calc(1px", "calc(2px * 3px)", "calc()", "12 px 3"] {
            assert_eq!(parse_len(bad, 10.0), None, "{bad}");
        }
        assert_eq!((px("50%", 10.0), px("3px", 10.0)), (None, Some(3.0)));
        for (name, v) in [("border", "solid windowtext 1.0pt"), ("border-radius", "4px/2px 1em"), ("margin", "0 AUTO"), ("vertical-align", "text-bottom"), ("background", "#fff url('a b.png') no-repeat center / 50% auto, linear-gradient(red, blue)"), ("color", "inherit"), ("color", "currentColor"), ("font-size", "x-large"), ("width", "fit-content"), ("height", "var(--h)"), ("padding", "0 10px"), ("padding-top", "0"), ("line-height", "1.5"), ("opacity", "1"), ("margin", "0 auto -3px"), ("border", "0"), ("border", "1px solid #abcdef"), ("font-size", "large"), ("font", "700 14px/20px Arial"), ("color", "#facade"), ("background", "url(ffffff) 0 0"), ("width", "calc(100% / 3)")] {
            assert!(valid(name, v), "{name}: {v}");
        }
        for (name, v) in [("padding", "0 10"), ("padding-top", "10"), ("letter-spacing", "0.3"), ("margin", "0 auto 7"), ("border", "1 solid red"), ("border-top-width", "2"), ("font-size", "14"), ("width", "600"), ("color", "facade"), ("background", "ffffff"), ("border-color", "ffffff red")] {
            assert!(!valid(name, v), "{name}: {v}");
        }
        assert_eq!(four("1 2 3", |s| s.parse::<i32>().unwrap()), Some([1, 2, 3, 2]));
        assert_eq!(tokens("1px solid rgb(1, 2, 3)"), ["1px", "solid", "rgb(1, 2, 3)"]);
        assert_eq!(commas("a, url(x,y), \"b,c\""), ["a", "url(x,y)", "\"b,c\""]);
        assert_eq!((font_size("Large", 10.0), font_size("120%", 10.0), html_font_size("+1"), html_font_size("-2")), (Some(18.0), Some(12.0), Some(18.0), Some(10.0)));
        assert_eq!((weight("bolder", 400), weight("bolder", 700), weight("lighter", 700), weight("650", 400), weight("x", 400)), (Some(700), Some(900), Some(400), Some(650), None));
    }

    #[test]
    fn colors() {
        assert!(NAMES.is_sorted_by_key(|n| n.0));
        let rgb = Color32::from_rgb;
        for (s, c) in [("#f00", rgb(255, 0, 0)), ("336699", rgb(0x33, 0x66, 0x99)), ("DarkOrange", rgb(255, 140, 0)), ("rgb(1, 2, 3)", rgb(1, 2, 3)), ("rgb(100% 0% 0%)", rgb(255, 0, 0)), ("hsl(120, 100%, 25%)", rgb(0, 128, 0)), ("hsla(0,0%,50%,1)", rgb(128, 128, 128))] {
            assert_eq!(parse_color(s), Some(c), "{s}");
        }
        for none in ["transparent", "rgba(0,0,0,0)", "#0000", "inherit", "#12", "#ggg", "rgb(1)", "ünicode"] {
            assert_eq!(parse_color(none), None, "{none}");
        }
        assert_eq!(parse_color("#ff000080").unwrap().a(), 128);
        assert_eq!((line_color("transparent"), line_color("red"), line_color("solid")), (Some(Color32::TRANSPARENT), Some(rgb(255, 0, 0)), None));
    }

    fn gradient(v: &str) -> Arc<Gradient> {
        let mut b = Backs::default();
        b.all(v);
        match &b.done()[..] {
            [Back { what: Fill::Gradient(g), .. }] => g.clone(),
            x => panic!("{v}: {x:?}"),
        }
    }

    #[test]
    fn gradients() {
        let (red, blue) = (Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 0, 255));
        // the colors at the four corners: top left, top right, bottom left, bottom right
        let corners = |v: &str| {
            let i = gradient(v).draw(vec2(100.0, 50.0));
            let [w, h] = i.size();
            [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].map(|(x, y)| i.pixels()[y * w + x])
        };
        let near = |a: Color32, b: Color32| a.to_array().iter().zip(b.to_array()).all(|(a, b)| a.abs_diff(b) < 12);
        for (v, reds, blues) in [
            ("linear-gradient(red, blue)", vec![0, 1], vec![2, 3]),
            ("linear-gradient(to right, red, blue)", vec![0, 2], vec![1, 3]),
            ("linear-gradient(90deg, #f00 0%, #00f 100%)", vec![0, 2], vec![1, 3]),
            ("-webkit-linear-gradient(left, red, blue)", vec![0, 2], vec![1, 3]),
            ("-webkit-linear-gradient(0deg, red, blue)", vec![0, 2], vec![1, 3]),
            ("linear-gradient(to top, red, blue) no-repeat", vec![2, 3], vec![0, 1]),
            ("linear-gradient(to bottom right, red, blue)", vec![0], vec![3]),
            ("linear-gradient(0.25turn, red, blue)", vec![0, 2], vec![1, 3]),
        ] {
            let c = corners(v);
            assert!(reds.iter().all(|i| near(c[*i], red)) && blues.iter().all(|i| near(c[*i], blue)), "{v}: {c:?}");
        }
        // the other two corners are in the middle of a slanting one
        let c = corners("linear-gradient(to bottom right, red, blue)");
        assert!(near(c[1], Color32::from_rgb(128, 0, 128)) && near(c[2], c[1]), "{c:?}");
        // from the middle, sharp edges, colors without a place
        let i = gradient("radial-gradient(circle closest-side, red, blue)").draw(vec2(100.0, 100.0));
        assert!(near(i.pixels()[50 * 100 + 50], red) && near(i.pixels()[0], blue));
        let i = gradient("linear-gradient(to right, red 50%, blue 50%)").draw(vec2(100.0, 1.0));
        assert_eq!((i.pixels()[49], i.pixels()[50]), (red, blue));
        let i = gradient("linear-gradient(to right, red, #0f0, blue)").draw(vec2(101.0, 1.0));
        assert!(near(i.pixels()[50], Color32::from_rgb(0, 255, 0)));
        let i = gradient("repeating-linear-gradient(to right, red 0, red 10px, blue 10px, blue 20px)").draw(vec2(100.0, 1.0));
        assert_eq!([0, 9, 10, 19, 20, 35].map(|x| i.pixels()[x] == red), [true, true, false, false, true, false]);
        let i = gradient("linear-gradient(to right, transparent, red)").draw(vec2(100.0, 1.0));
        assert!(i.pixels()[0].a() < 5 && i.pixels()[50].a().abs_diff(128) < 4);
        assert_eq!((gradient("linear-gradient(#fff,#fff)").flat(), gradient("linear-gradient(red, blue)").flat()), (Some(Color32::WHITE), None));
        assert_eq!((gradient("linear-gradient(red, blue)").tone(), gradient("linear-gradient(transparent, #fff)").tone()), (Some(Color32::from_rgb(127, 0, 127)), None));
    }

    #[test]
    fn backgrounds() {
        let mut b = Backs::default();
        assert_eq!(b.all("#fff url('https://x.com/a b.png') no-repeat center/cover"), Some(Color32::WHITE));
        let l = b.done();
        assert!(matches!(&l[0].what, Fill::Picture(u) if u == "https://x.com/a b.png"));
        assert_eq!((l[0].size, l[0].pos, l[0].repeat), (Size::Cover, [Len::Pct(50.0); 2], [false; 2]));
        // the long names count over what came before them
        let mut b = Backs::default();
        b.all("url(a.png), linear-gradient(red, blue)");
        b.size("100% auto, contain");
        b.position("top right");
        b.repeat("repeat-x");
        let l = b.done();
        assert_eq!((l.len(), l[0].size, l[1].size), (2, Size::Of(Some(Len::Pct(100.0)), None), Size::Contain));
        assert_eq!((l[1].pos, l[1].repeat), ([Len::Pct(100.0), Len::Pct(0.0)], [true, false]));
        let mut b = Backs::attr(" bg.gif ");
        assert_eq!(b.list.len(), 1);
        assert_eq!(b.all("none"), None);
        assert!(b.done().is_empty() && Backs::attr("").done().is_empty());
        assert_eq!(position(&["bottom"]), [Len::Pct(50.0), Len::Pct(100.0)]);
        assert_eq!(position(&["right", "10px", "top", "5px"]), [Len::Sum(-10.0, 100.0), Len::Px(5.0)]);
        assert_eq!(position(&["bottom", "10%", "left"]), [Len::Pct(0.0), Len::Pct(90.0)]);
    }
}
