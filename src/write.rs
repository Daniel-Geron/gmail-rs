//! What a message is written in: its window or reply card, the text with its fonts, links and
//! pictures, the toolbars, files, templates and signatures. (The people it goes to are in
//! people.rs, its way out in sending.rs.)

use crate::app::{Act, App, Popup, now};
use crate::bidi::{Tip, wt};
use crate::compose::{Compose, Kind, MAX_FILES};
use crate::edit::{Line, Looks, Shown};
use crate::mail::{Ev, Purpose};
use crate::mime::Part;
use crate::model::{Address, Attachment, Message};
use crate::people;
use crate::rich::*;
use crate::theme::{Pal, bold, font, icon, icon_font, medium, mix};
use crate::widgets::{Rows, chosen, hline, icon_btn, lit, triangle};
use egui::{Align, Align2, Color32, Context, CornerRadius, Event, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Popup as Menu, PopupCloseBehavior, Rect, RectAlign, RichText, Sense, Stroke, StrokeKind, TextFormat, Ui, UiBuilder, pos2, vec2};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// A message's window, its title bar, and a minimized one (as big as Gmail's).
const W: f32 = 540.0;
const H: f32 = 560.0;
const BAR: f32 = 40.0;
const SMALL: f32 = 280.0;
/// the formatting bar and the row with "Send", with the room around them
const TOOLS: f32 = 44.0;
const SEND: f32 = 56.0;
/// How wide a picture is at most ("Best fit").
const FIT: f32 = 562.0;

/// What's done about a message, once it's back in its place (see [`App::do_compose`]).
pub enum Do {
    Send,
    SendArchive,
    Schedule,
    Close,
    Discard,
    /// a reply gets a window of its own (true: to change its subject)
    PopOut(bool),
    Attach,
    Photos,
    Remove(u64),
    Open(u64),
    From(usize),
    /// to the next message being written (-1: the one before)
    Next(i32),
    Kind(Kind),
    /// the link dialog
    Link,
    Go(String),
    Template(usize),
    /// as a new template, or in place of this one
    SaveTemplate(Option<usize>),
    DeleteTemplate(usize),
    Print,
    /// Settings, where signatures are written
    Signatures,
}

/// A change to the text, or to how it looks.
pub enum Edit {
    Toggle(u64),
    Set(u64, u64),
    Lines(u64, u64),
    List(bool),
    Indent(i32),
    /// the next bigger or smaller size, the next font
    Size(i32),
    Font(i32),
    Clear,
    Undo,
    Redo,
    /// in place of what's selected, with its own looks
    Insert(String, Rich),
    /// in place of these characters, looking like what's there
    Type((usize, usize), String),
    All,
    Unlink,
    /// no formatting from here on
    Plain,
}

/// What a key means in the text.
enum Mean {
    Edit(Edit),
    Copy(bool),
    Paste(String),
    PastePlain,
    /// Tab (true: with Shift)
    Tab(bool),
    Link,
    /// the spellings of the next wrong word
    Spell,
}

/// What was copied from a message here, with everything it had: other programs get HTML and text.
pub struct Clip {
    plain: String,
    text: String,
    rich: Rich,
    files: Vec<Part>,
}

fn has(ctx: &Context, id: Option<Id>) -> bool {
    id.is_some_and(|i| ctx.memory(|m| m.has_focus(i)))
}

fn typed(e: &Event) -> bool {
    matches!(e, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Copy | Event::Ime(_) | Event::Key { pressed: true, .. })
}

fn is_key(e: &Event, keys: &[Key]) -> bool {
    matches!(e, Event::Key { key, pressed: true, modifiers: m, .. } if keys.contains(key) && !m.ctrl && !m.command && !m.alt)
}

fn meaning(e: &Event) -> Option<Mean> {
    use Edit::*;
    let (key, m) = match e {
        Event::Key { key, pressed: true, modifiers, .. } => (*key, *modifiers),
        Event::Copy => return Some(Mean::Copy(false)),
        Event::Cut => return Some(Mean::Copy(true)),
        Event::Paste(s) => return Some(Mean::Paste(s.clone())),
        _ => return None,
    };
    let edit = match (m.ctrl || m.command, m.shift, m.alt) {
        (false, back, false) if key == Key::Tab => return Some(Mean::Tab(back)),
        (true, false, false) => match key {
            Key::B => Toggle(BOLD),
            Key::I => Toggle(ITALIC),
            Key::U => Toggle(UNDERLINE),
            Key::K => return Some(Mean::Link),
            Key::M => return Some(Mean::Spell),
            Key::Backslash => Clear,
            Key::OpenBracket => Indent(-1),
            Key::CloseBracket => Indent(1),
            Key::Z => Undo,
            Key::Y => Redo,
            Key::A => All,
            _ => return None,
        },
        (true, true, false) => match key {
            Key::Z => Redo,
            Key::X => Toggle(STRIKE),
            Key::Num7 => List(true),
            Key::Num8 => List(false),
            Key::Num9 => Lines(QUOTE, QUOTED),
            Key::Num5 => Font(-1),
            Key::Num6 => Font(1),
            Key::Minus => Size(-1),
            Key::Plus | Key::Equals => Size(1),
            Key::L => Lines(ALIGN, LEFT),
            Key::E => Lines(ALIGN, CENTER),
            Key::R => Lines(ALIGN, RIGHT),
            Key::Comma => Lines(DIR, RTL),
            Key::Period => Lines(DIR, LTR),
            Key::V => return Some(Mean::PastePlain),
            _ => return None,
        },
        (false, true, true) if key == Key::Num5 => Toggle(STRIKE),
        _ => return None,
    };
    Some(Mean::Edit(edit))
}

impl Edit {
    /// Does it, and puts the cursor back into the text.
    pub fn apply(self, ctx: &Context, c: &mut Compose, t: f64) {
        let n = c.body.chars().count();
        let mut sel = (c.ui.sel.0.min(n), c.ui.sel.1.min(n));
        let was = c.print();
        let steps = |now: u64, by: i32, n: usize| (now as i32 + by).clamp(0, n as i32 - 1) as u64;
        match self {
            Edit::Toggle(s) => c.rich.toggle(&c.body, s, sel),
            Edit::Set(mask, bits) => c.rich.set(&c.body, sel, mask, bits),
            // (what a line has already is taken off again; what's in no quote any more is written here)
            Edit::Lines(QUOTE, _) if c.rich.line_at(&c.body, sel.0) & QUOTE != 0 => c.rich.set_lines(&c.body, sel, QUOTE | OLD, 0),
            Edit::Lines(mask, bits) => {
                let on = c.rich.line_at(&c.body, sel.0) & mask == bits;
                c.rich.set_lines(&c.body, sel, mask, if on && mask != ALIGN { 0 } else { bits });
            }
            Edit::List(numbered) => sel = c.rich.toggle_list(&mut c.body, sel, numbered),
            Edit::Indent(by) => sel = c.rich.indent(&mut c.body, sel, by),
            Edit::Size(by) => {
                // from small to huge (0 is normal, the first of them in the bits)
                const ORDER: [u64; 4] = [1, 0, 2, 3];
                let now = (c.rich.active(&c.body, sel) & SIZE) >> SIZE_SHIFT;
                let k = ORDER.iter().position(|o| *o == now).unwrap_or(1) as u64;
                c.rich.set(&c.body, sel, SIZE, ORDER[steps(k, by, 4) as usize] << SIZE_SHIFT);
            }
            Edit::Font(by) => {
                let now = (c.rich.active(&c.body, sel) & FONT) >> FONT_SHIFT;
                c.rich.set(&c.body, sel, FONT, steps(now, by, FONTS.len()) << FONT_SHIFT);
            }
            Edit::Clear => c.rich.clear(&c.body, sel),
            Edit::Undo | Edit::Redo => {
                let step = if matches!(self, Edit::Undo) { c.ui.history.undo() } else { c.ui.history.redo() };
                if let Some(s) = step {
                    (c.body, c.rich) = (s.body, s.rich);
                    sel = (s.cursor.0.min(s.cursor.1), s.cursor.0.max(s.cursor.1));
                }
            }
            Edit::Insert(text, mut rich) => {
                rich.make_own();
                let end = c.rich.insert(&mut c.body, sel, &text, &rich);
                sel = (end, end);
            }
            Edit::Type((a, b), text) => {
                let old = c.body.clone();
                let byte = |k: usize| old.char_indices().nth(k).map_or(old.len(), |x| x.0);
                c.body.replace_range(byte(a)..byte(b), &text);
                let end = a + text.chars().count();
                let end = c.rich.edited(&old, &mut c.body, Some(end)).unwrap_or(end);
                sel = (end, end);
            }
            // (all of it: the mail that's answered, too, as in Gmail)
            Edit::All => {
                if !c.show_quote && c.can_unfold() {
                    c.unfold();
                }
                sel = (0, c.body.chars().count());
            }
            Edit::Unlink => {
                if let Some((a, b, _)) = c.rich.link_span(sel.0) {
                    let text: String = c.body.chars().skip(a).take(b - a).collect();
                    c.rich.set_link(&mut c.body, (a, b), &text, "");
                }
            }
            Edit::Plain => {
                c.flatten();
                sel = (0, 0);
            }
        }
        c.ui.sel = sel;
        c.ui.picture = None;
        if let Some(id) = c.ui.body_id {
            people::select(ctx, id, sel);
            ctx.memory_mut(|m| m.request_focus(id));
        }
        if c.print() != was {
            c.touch(t);
        }
        ctx.request_repaint();
    }
}

// ------------------------------------------------------------------ how the text looks

/// A font of the menu, for this letter, and whether it has to be slanted.
fn face(k: u64, strong: bool, italic: bool, c: char) -> (FontFamily, bool) {
    // (their places in `fonts::COMMON`)
    const AT: [u8; 11] = [0, 1, crate::fonts::MONO, 7, 8, 9, 10, 2, 4, 5, 3];
    crate::fonts::face(AT.get(k as usize).copied().unwrap_or(0), if strong { 700 } else { 400 }, italic, c.encode_utf8(&mut [0; 4]))
}

fn family(k: u64, strong: bool) -> FontFamily {
    face(k, strong, false, 'a').0
}

fn rgb(c: u32) -> Color32 {
    crate::theme::hex(c)
}

/// A color picked for the text on a dark theme: lighter, where it couldn't be read.
fn readable(c: Color32, behind: Color32, dark: bool) -> Color32 {
    let light = |c: Color32| (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0;
    if dark && (light(c) - light(behind)).abs() < 0.3 { mix(c, if light(behind) < 0.5 { Color32::WHITE } else { Color32::BLACK }, 0.75) } else { c }
}

/// The text the way it'll be in the mail. `at`: its styles, `end`: the last line's settings.
fn looks(pal: &Pal, c: &Compose, text: &str, at: &[u64], end: u64) -> Looks {
    let format = |bits: u64, linked: bool, ch: char| {
        let (family, italics) = face((bits & FONT) >> FONT_SHIFT, bits & BOLD != 0, bits & ITALIC != 0, ch);
        let size = SIZES[((bits & SIZE) >> SIZE_SHIFT) as usize].2;
        let back = c.rich.color((bits & BACK) >> BACK_SHIFT).map(rgb);
        let color = match c.rich.color((bits & COLOR) >> COLOR_SHIFT) {
            Some(x) => readable(rgb(x), back.unwrap_or(pal.panel), pal.dark),
            None if linked => pal.link,
            None => back.map_or(pal.text, |b| readable(pal.text, b, pal.dark)),
        };
        let line = |on: bool| if on { Stroke::new(1.0, color) } else { Stroke::NONE };
        TextFormat {
            font_id: FontId::new(size, family),
            color,
            background: back.unwrap_or(Color32::TRANSPARENT),
            italics,
            underline: line(linked || bits & UNDERLINE != 0),
            strikethrough: line(bits & STRIKE != 0),
            line_height: Some((size * 1.5).round()),
            ..Default::default()
        }
    };
    let mut out = Looks { base: Some(format(0, false, 'a')), own: true, hold: c.ui.hold, ..Default::default() };
    if c.plain {
        return out;
    }
    // addresses that were just typed become links in the mail
    let mut web = vec![];
    for (from, line) in text.split('\n').scan(0, |i, l| {
        let from = *i;
        *i += l.chars().count() + 1;
        Some((from, l))
    }) {
        // (not while it's still being typed)
        web.extend(crate::mime::web_words(line).into_iter().map(|(a, b)| (from + a, from + b)).filter(|w| w.1 != c.ui.sel.1 || c.ui.sel.0 != c.ui.sel.1));
    }
    let mut web = web.into_iter().peekable();
    let mut known: Vec<((u64, bool, bool), u16)> = vec![];
    let n = text.chars().count();
    let mut hang = 0;
    let mut start = true;
    for (i, ch) in text.chars().enumerate() {
        let bits = at.get(i).copied().unwrap_or(0);
        while web.next_if(|w| w.1 <= i).is_some() {}
        let linked = c.rich.link_at(i).is_some() && at.len() == c.rich.at.len() || web.peek().is_some_and(|w| w.0 <= i);
        let key = (bits & (BOLD | ITALIC | UNDERLINE | STRIKE | FONT | SIZE | COLOR | BACK), linked && ch != '\n', bits & ITALIC != 0 && ch as u32 >= 0x600);
        let f = known.iter().find(|k| k.0 == key).map(|k| k.1).unwrap_or_else(|| {
            let f = out.number(format(key.0, key.1, ch));
            known.push((key, f));
            f
        });
        out.chars.push(f);
        if start && bits & LIST != 0 {
            hang += 1;
        } else {
            start = false;
        }
        if ch == '\n' {
            out.lines.push(line_of(bits, hang));
            (hang, start) = (0, true);
        }
    }
    out.lines.push(line_of(end, hang));
    if out.lines.iter().all(|l| *l == Line::default()) {
        out.lines.clear();
    }
    debug_assert_eq!(out.chars.len(), n);
    if at.len() == c.rich.at.len() {
        out.pictures = c.rich.pictures(text).into_iter().map(|(i, p)| (i, shown_size(c, &p))).collect();
    }
    out
}

/// How big a picture in the text is: as it says, or as it is.
fn shown_size(c: &Compose, p: &Picture) -> egui::Vec2 {
    if p.w > 0 && p.h > 0 {
        return vec2(p.w as f32, p.h as f32);
    }
    let real = c.files.iter().find(|f| f.cid == p.cid).and_then(|f| picture_size(&f.data)).map(|s| fit(s, FIT));
    let real = real.map_or(vec2(160.0, 90.0), |(w, h)| vec2(w as f32, h as f32));
    match (p.w, p.h) {
        (0, 0) => real,
        (w, 0) => real * (w as f32 / real.x.max(1.0)),
        (_, h) => real * (h as f32 / real.y.max(1.0)),
    }
}

/// How a line is set: Gmail's lists are 40 px deep and their items 15 more.
fn line_of(bits: u64, hang: usize) -> Line {
    let deep = ((bits & INDENT) >> INDENT_SHIFT) as f32;
    Line {
        align: match bits & ALIGN {
            LEFT => Some(Align::Min),
            CENTER => Some(Align::Center),
            RIGHT => Some(Align::Max),
            _ => None,
        },
        indent: if hang > 0 { 40.0 * (deep + 1.0) + 15.0 } else { 40.0 * deep },
        hang,
        rtl: match bits & DIR {
            LTR => Some(false),
            RTL => Some(true),
            _ => None,
        },
        quote: quotes(bits),
    }
}

/// A red wavy line, as browsers put it under misspelled words.
fn wavy(p: &egui::Painter, x: egui::Rangef, y: f32, color: Color32) {
    let mut pts = vec![];
    let mut at = x.min;
    while at < x.max {
        pts.push(pos2(at, y + if pts.len() % 2 == 0 { 1.0 } else { -1.0 }));
        at += 2.0;
    }
    if pts.len() > 1 {
        p.line(pts, Stroke::new(1.0, color));
    }
}

// ------------------------------------------------------------------ toolbar buttons

/// A small square button. `draw` puts its icon in, in the color it gets.
fn tool(ui: &mut Ui, pal: &Pal, w: f32, tip: &str, on: bool, enabled: bool, draw: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    if on || enabled && lit(&resp) {
        ui.painter().rect_filled(r, CornerRadius::same(4), if on { pal.nav_on } else { pal.hover });
    }
    let color = if on { pal.nav_on_text } else if enabled { pal.dim } else { mix(pal.panel, pal.faint, 0.45) };
    draw(ui.painter(), r, color);
    resp.tip(tip)
}

fn glyph(g: &'static str, size: f32) -> impl FnOnce(&egui::Painter, Rect, Color32) {
    move |p, r, c| {
        p.text(r.center(), Align2::CENTER_CENTER, g, icon_font(size), c);
    }
}

/// An icon with the little triangle of a menu after it.
fn with_menu(g: &'static str, size: f32) -> impl FnOnce(&egui::Painter, Rect, Color32) {
    move |p, r, c| {
        p.text(r.center() - vec2(6.0, 0.0), Align2::CENTER_CENTER, g, icon_font(size), c);
        triangle(p, pos2(r.right() - 9.0, r.center().y), c);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Undo,
    Redo,
    Gap,
    Font,
    Size,
    Toggle(u64),
    Color,
    Align,
    List(bool),
    Indent(i32),
    Quote,
    Clear,
    Dir(bool),
}

/// Gmail's order.
const BAR_TOOLS: [Tool; 24] = [
    Tool::Undo,
    Tool::Redo,
    Tool::Gap,
    Tool::Font,
    Tool::Gap,
    Tool::Size,
    Tool::Gap,
    Tool::Toggle(BOLD),
    Tool::Toggle(ITALIC),
    Tool::Toggle(UNDERLINE),
    Tool::Color,
    Tool::Gap,
    Tool::Align,
    Tool::List(true),
    Tool::List(false),
    Tool::Indent(-1),
    Tool::Indent(1),
    Tool::Gap,
    Tool::Quote,
    Tool::Toggle(STRIKE),
    Tool::Gap,
    Tool::Dir(false),
    Tool::Dir(true),
    Tool::Clear,
];

impl Tool {
    fn width(self) -> f32 {
        match self {
            Tool::Gap => 7.0,
            Tool::Font => 92.0,
            Tool::Size | Tool::Color | Tool::Align => 36.0,
            _ => 28.0,
        }
    }
}

/// What the text is at the cursor, for the toolbar.
struct Now {
    bits: u64,
    line: u64,
    list: Option<bool>,
    undo: bool,
    redo: bool,
}

/// A menu of the bars under the text: it opens over its button, as in Gmail.
fn above<'a>(button: &egui::Response) -> Menu<'a> {
    Menu::menu(button).align(RectAlign::TOP_START)
}

fn tool_ui(ui: &mut Ui, pal: &Pal, t: Tool, n: &Now, edits: &mut Vec<Edit>, open: &mut bool) {
    let mut add = |hit: bool, e: Edit| {
        if hit {
            edits.push(e);
        }
    };
    match t {
        Tool::Undo => add(tool(ui, pal, 28.0, "Undo (Ctrl+Z)", false, n.undo, glyph(icon::UNDO, 15.0)).clicked() && n.undo, Edit::Undo),
        Tool::Redo => add(tool(ui, pal, 28.0, "Redo (Ctrl+Y)", false, n.redo, glyph(icon::REDO, 15.0)).clicked() && n.redo, Edit::Redo),
        Tool::Gap => {
            let (r, _) = ui.allocate_exact_size(vec2(t.width(), 28.0), Sense::hover());
            ui.painter().vline(r.center().x, r.center().y - 9.0..=r.center().y + 9.0, Stroke::new(1.0, pal.line));
        }
        Tool::Font => {
            let k = (n.bits & FONT) >> FONT_SHIFT;
            let name = FONTS.get(k as usize).unwrap_or(&FONTS[0]).0;
            let r = tool(ui, pal, t.width(), "Font", false, true, |p, r, c| {
                let g = crate::bidi::truncated(p, name, font(13.0), c, r.width() - 24.0);
                p.galley(pos2(r.left() + 6.0, r.center().y - g.size().y / 2.0), g, c);
                triangle(p, pos2(r.right() - 9.0, r.center().y), c);
            });
            *open |= above(&r)
                .show(|ui| {
                    crate::theme::menu_pad(ui);
                    ui.set_min_width(190.0);
                    for (i, f) in FONTS.iter().enumerate() {
                        add(choice(ui, pal, i as u64 == k, f.0, FontId::new(14.0, family(i as u64, false)), 30.0), Edit::Set(FONT, (i as u64) << FONT_SHIFT));
                    }
                })
                .is_some();
        }
        Tool::Size => {
            let k = (n.bits & SIZE) >> SIZE_SHIFT;
            let r = tool(ui, pal, t.width(), "Size (Ctrl+Shift+- and +)", false, true, with_menu(icon::TEXT_SIZE, 15.0));
            *open |= above(&r)
                .show(|ui| {
                    crate::theme::menu_pad(ui);
                    ui.set_min_width(140.0);
                    for i in [1u64, 0, 2, 3] {
                        let s = SIZES[i as usize];
                        add(choice(ui, pal, i == k, s.0, FontId::new(s.2, family(0, false)), (s.2 * 1.5).max(30.0)), Edit::Set(SIZE, i << SIZE_SHIFT));
                    }
                })
                .is_some();
        }
        Tool::Toggle(s) => {
            let (g, tip) = match s {
                BOLD => (icon::BOLD, "Bold (Ctrl+B)"),
                ITALIC => (icon::ITALIC, "Italic (Ctrl+I)"),
                UNDERLINE => (icon::UNDERLINE, "Underline (Ctrl+U)"),
                _ => (icon::STRIKE, "Strikethrough (Alt+Shift+5)"),
            };
            add(tool(ui, pal, 28.0, tip, n.bits & s != 0, true, glyph(g, 15.0)).clicked(), Edit::Toggle(s));
        }
        Tool::Color => {
            let r = tool(ui, pal, t.width(), "Text color", false, true, with_menu(icon::TEXT_COLOR, 15.0));
            *open |= above(&r)
                .close_behavior(PopupCloseBehavior::CloseOnClick)
                .show(|ui| {
                    ui.spacing_mut().item_spacing = vec2(16.0, 6.0);
                    ui.horizontal(|ui| {
                        for (name, mask, shift) in [("Background color", BACK, BACK_SHIFT), ("Text color", COLOR, COLOR_SHIFT)] {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(name).size(12.0).color(pal.dim));
                                if let Some(k) = palette(ui, pal, (n.bits & mask) >> shift) {
                                    // (white behind it is what it has anyway)
                                    add(true, Edit::Set(mask, if mask == BACK && k == 8 { 0 } else { k << shift }));
                                    ui.close();
                                }
                            });
                        }
                    });
                })
                .is_some();
        }
        Tool::Align => {
            const ALL: [(u64, &str, &str); 3] = [(LEFT, icon::ALIGN_LEFT, "Align left (Ctrl+Shift+L)"), (CENTER, icon::ALIGN_CENTER, "Align center (Ctrl+Shift+E)"), (RIGHT, icon::ALIGN_RIGHT, "Align right (Ctrl+Shift+R)")];
            let on = n.line & ALIGN;
            let g = ALL.iter().find(|a| a.0 == on).map_or(ALL[0].1, |a| a.1);
            let r = tool(ui, pal, t.width(), "Align", false, true, with_menu(g, 15.0));
            *open |= above(&r)
                .show(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                    ui.horizontal(|ui| {
                        for (bits, g, tip) in ALL {
                            add(tool(ui, pal, 28.0, tip, on == bits, true, glyph(g, 15.0)).clicked(), Edit::Lines(ALIGN, bits));
                        }
                    });
                })
                .is_some();
        }
        Tool::List(true) => add(tool(ui, pal, 28.0, "Numbered list (Ctrl+Shift+7)", n.list == Some(true), true, glyph(icon::NUMBERS, 15.0)).clicked(), Edit::List(true)),
        Tool::List(false) => add(tool(ui, pal, 28.0, "Bulleted list (Ctrl+Shift+8)", n.list == Some(false), true, glyph(icon::BULLETS, 15.0)).clicked(), Edit::List(false)),
        Tool::Indent(by) => {
            let (g, tip) = if by < 0 { (icon::OUTDENT, "Indent less (Ctrl+[)") } else { (icon::INDENT, "Indent more (Ctrl+])") };
            add(tool(ui, pal, 28.0, tip, false, true, glyph(g, 15.0)).clicked(), Edit::Indent(by));
        }
        Tool::Quote => add(tool(ui, pal, 28.0, "Quote (Ctrl+Shift+9)", n.line & QUOTE != 0, true, glyph(icon::QUOTE, 15.0)).clicked(), Edit::Lines(QUOTE, QUOTED)),
        Tool::Clear => add(tool(ui, pal, 28.0, "Remove formatting (Ctrl+\\)", false, true, glyph(icon::UNFORMAT, 15.0)).clicked(), Edit::Clear),
        Tool::Dir(rtl) => {
            let (g, tip) = if rtl { (icon::RTL, "Right to left (Ctrl+Shift+,)") } else { (icon::LTR, "Left to right (Ctrl+Shift+.)") };
            let bits = if rtl { RTL } else { LTR };
            add(tool(ui, pal, 28.0, tip, n.line & DIR == bits, true, glyph(g, 15.0)).clicked(), Edit::Lines(DIR, bits));
        }
    }
}

/// A row of a menu of which one is chosen.
fn choice(ui: &mut Ui, pal: &Pal, on: bool, text: &str, font: FontId, h: f32) -> bool {
    // (a menu that's opened for the first time asks how wide it has to be)
    let w = if ui.is_sizing_pass() { (crate::bidi::no_wrap(ui.painter(), text, font.clone(), pal.text).size().x + 44.0).min(ui.available_width()) } else { ui.available_width() };
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if lit(&resp) {
        ui.painter().rect_filled(r, CornerRadius::same(4), pal.hover);
    }
    if on {
        ui.painter().text(pos2(r.left() + 14.0, r.center().y), Align2::CENTER_CENTER, icon::CHECK, icon_font(14.0), pal.text);
    }
    let g = crate::bidi::truncated(ui.painter(), text, font, pal.text, r.width() - 40.0);
    ui.painter().galley(pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, pal.text);
    chosen(ui, &resp)
}

/// A row that opens another menu, in line with the [`choice`]s around it.
fn submenu(ui: &mut Ui, text: &str, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 30.0;
        ui.menu_button(text, |ui| {
            crate::theme::menu_pad(ui);
            add(ui)
        });
    });
}

/// Gmail's 64 colors. Returns the number of the one that was clicked.
fn palette(ui: &mut Ui, pal: &Pal, on: u64) -> Option<u64> {
    const C: f32 = 18.0;
    let mut hit = None;
    let (all, area) = ui.allocate_exact_size(vec2(C * 8.0, C * 8.0 + 8.0), Sense::hover());
    for (i, c) in PALETTE.iter().enumerate() {
        let row = i / 8;
        let gap = if row > 1 { 8.0 } else if row > 0 { 4.0 } else { 0.0 };
        let r = Rect::from_min_size(all.min + vec2((i % 8) as f32 * C, row as f32 * C + gap), vec2(C, C));
        let resp = ui.interact(r, area.id.with(i), Sense::click());
        ui.painter().rect_filled(r.shrink(1.0), 0.0, rgb(*c));
        if resp.hovered() || on == i as u64 + 1 {
            ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, pal.text), StrokeKind::Inside);
        }
        if on == i as u64 + 1 {
            let c = readable(Color32::BLACK, rgb(*c), true);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::CHECK, icon_font(13.0), c);
        }
        if resp.clicked() {
            hit = Some(i as u64 + 1);
        }
    }
    hit
}

// ------------------------------------------------------------------ pictures and files

fn is_picture(p: &Part) -> bool {
    matches!(p.mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp")
}

fn picture_size(data: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// A picture's size when it's at most `most` wide.
fn fit((w, h): (u32, u32), most: f32) -> (u32, u32) {
    let k = (most / w.max(1) as f32).min(1.0);
    ((w as f32 * k).round().max(1.0) as u32, (h as f32 * k).round().max(1.0) as u32)
}

/// Puts a picture into the text at the cursor.
fn put_picture(ctx: &Context, c: &mut Compose, mut p: Part, t: f64) {
    let (w, h) = picture_size(&p.data).map_or((0, 0), |s| fit(s, FIT));
    p.cid = format!("ii_{:x}", p.id);
    let pic = Picture { cid: p.cid.clone(), w, h, name: p.name.clone() };
    c.files.push(p);
    let end = c.rich.set_picture(&mut c.body, c.ui.sel, &pic);
    c.ui.sel = (end, end);
    if let Some(id) = c.ui.body_id {
        people::select(ctx, id, c.ui.sel);
        ctx.memory_mut(|m| m.request_focus(id));
    }
    c.touch(t);
}

/// The formatted text on the clipboard, if that's what's there. (Never in tests: it's the user's.)
fn clipboard_html() -> Option<String> {
    if crate::sys::headless() {
        return None;
    }
    arboard::Clipboard::new().ok()?.get().html().ok().filter(|h| !h.trim().is_empty())
}

// ------------------------------------------------------------------ the message

impl App {
    /// Which message the keyboard is in: one of its boxes or its Send button has the focus.
    pub fn writing(&self) -> Option<u64> {
        let f = self.ctx.memory(|m| m.focused())?;
        self.composes.iter().find(|c| Self::in_message(c, f)).map(|c| c.id)
    }

    fn in_message(c: &Compose, f: Id) -> bool {
        [c.ui.subject_id, c.ui.body_id, c.ui.send_id, c.ui.boxes[1], c.ui.boxes[2], c.ui.boxes[3]].contains(&Some(f))
    }

    /// Runs `f` on a message while it's out of the list.
    fn lend<R>(&mut self, id: u64, f: impl FnOnce(&mut App, &mut Compose) -> R) -> Option<R> {
        let i = self.composes.iter().position(|c| c.id == id)?;
        let mut c = self.composes.remove(i);
        // (while there's a dialog the keyboard is in that; the message gets it afterwards)
        let later = if self.popup.is_some() { std::mem::take(&mut c.focus) } else { 0 };
        let r = f(self, &mut c);
        if c.focus == 0 {
            c.focus = later;
        }
        self.composes.insert(i.min(self.composes.len()), c);
        Some(r)
    }

    /// Takes out the first event that means something to the message rather than to the box it
    /// was typed into. What was typed before it goes there first: then it waits for the next
    /// frame, and so does everything after it. (On a busy PC a frame has more than one key in it,
    /// and none may end up in the wrong place.)
    fn ahead(&mut self, ctx: &Context, mine: impl Fn(&Event) -> bool) -> Option<Event> {
        let (hit, later) = ctx.input_mut(|i| {
            let k = i.events.iter().position(&mine)?;
            let wait = i.events[..k].iter().any(typed);
            let mut rest = i.events.split_off(k);
            let hit = (!wait).then(|| rest.remove(0));
            Some((hit, rest))
        })?;
        if hit.is_none() || !later.is_empty() {
            self.later = later;
            ctx.request_repaint();
        }
        hit
    }

    fn copy(&mut self, ctx: &Context, c: &Compose) {
        let (text, rich) = c.rich.slice(&c.body, c.ui.sel);
        if text.is_empty() {
            return;
        }
        let plain = rich.plain(&text);
        let html = rich.html(&text);
        if c.plain {
            ctx.copy_text(plain.clone());
        } else {
            crate::sys::copy_rich(ctx, &html, &plain);
        }
        self.clip = Some(Clip { plain, text, rich, files: c.files.iter().filter(|f| !f.is_file()).cloned().collect() });
    }

    /// Puts what's on the clipboard in place of what's selected. `s`: its plain text.
    fn paste(&mut self, ctx: &Context, c: &mut Compose, s: &str, plain: bool, t: f64) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        let own = self.clip.as_ref().filter(|k| k.plain == s);
        if !plain && !c.plain {
            if let Some(k) = own {
                // its pictures come along
                for p in k.rich.pictures(&k.text) {
                    if !c.files.iter().any(|f| f.cid == p.1.cid) {
                        c.files.extend(k.files.iter().find(|f| f.cid == p.1.cid).cloned());
                    }
                }
                return Edit::Insert(k.text.clone(), k.rich.clone()).apply(ctx, c, t);
            }
            if let Some(h) = clipboard_html() {
                let (mut text, mut rich) = crate::rich::from_html(&h);
                c.without_strangers(&mut text, &mut rich);
                if !text.trim().is_empty() {
                    return Edit::Insert(text, rich).apply(ctx, c, t);
                }
            }
        }
        if !s.is_empty() {
            Edit::Type(c.ui.sel, s).apply(ctx, c, t);
        }
    }

    /// Everything above the text: who it's from and to, and its subject.
    fn fields(&mut self, ui: &mut Ui, c: &mut Compose, out: &mut Vec<Do>) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let t = now(&ctx);
        let w = ui.available_width();
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = 0.0;
        if self.accts.len() > 1 && !c.inline {
            if let Some(i) = people::from_menu(ui, &pal, &self.accts, &mut self.images, c) {
                out.push(Do::From(i));
            }
            hline(ui, pal.line);
        }

        // To, Cc and Bcc are one line while something else is being written
        let elsewhere = has(&ctx, c.ui.subject_id) || has(&ctx, c.ui.body_id);
        if matches!(c.focus, 1 | 4 | 5) || c.ui.focus.is_some() || c.ui.boxes.iter().any(|b| has(&ctx, *b)) {
            c.ui.people_open = true;
        } else if c.ui.people_open && elsewhere && !ctx.input(|i| i.pointer.any_down()) {
            c.ui.people_open = false;
            people::finish_all(&self.accts, c);
        }
        if c.ui.people_open {
            let all: Vec<(u8, u8)> = [(1, 1, true), (2, 4, c.show_cc), (3, 5, c.show_bcc)].into_iter().filter(|x| x.2).map(|x| (x.0, x.1)).collect();
            for (k, (which, code)) in all.iter().enumerate() {
                let focus = c.focus == *code;
                if focus {
                    c.focus = 0;
                }
                let mut did = people::field(ui, &pal, &self.accts, &mut self.images, c, *which, focus);
                changed |= did.changed;
                if !did.later.is_empty() {
                    self.later.append(&mut did.later);
                    ctx.request_repaint();
                }
                let next = match did.go {
                    Some(true) => Some(all.get(k + 1).map_or(if c.inline { 3 } else { 2 }, |n| n.1)),
                    Some(false) if k > 0 => Some(all[k - 1].1),
                    _ => None,
                };
                match did.show {
                    Some(2) => (c.show_cc, c.focus) = (true, 4),
                    Some(_) => (c.show_bcc, c.focus) = (true, 5),
                    None => {}
                }
                if let Some(n) = next {
                    c.focus = n;
                    ctx.request_repaint();
                }
                if !c.inline || k + 1 < all.len() {
                    hline(ui, pal.line);
                }
            }
        } else {
            if people::one_line(ui, &pal, c, w).clicked() {
                c.focus = 1;
                ctx.request_repaint();
            }
            if !c.inline {
                hline(ui, pal.line);
            }
        }

        if !c.inline {
            if has(&ctx, c.ui.subject_id) {
                if let Some(Event::Key { key, modifiers, .. }) = self.ahead(&ctx, |e| is_key(e, &[Key::Tab, Key::Enter])) {
                    c.focus = if key == Key::Tab && modifiers.shift { if c.show_bcc { 5 } else if c.show_cc { 4 } else { 1 } } else { 3 };
                    ctx.request_repaint();
                }
            }
            let r = crate::edit::text_edit(ui, &mut c.subject, font(14.0), false, "subject", |t| t.frame(Frame::NONE).desired_width(w).hint_text("Subject").margin(Margin::symmetric(0, 7)).lock_focus(true));
            c.ui.subject_id = Some(r.id);
            if c.focus == 2 {
                c.focus = 0;
                r.request_focus();
            }
            people::hold_keys(&ctx, r.id);
            changed |= r.changed();
            hline(ui, pal.line);
        }
        if changed {
            c.touch(t);
        }
    }

    /// The text. `least`: how high it is at least.
    fn text_ui(&mut self, ui: &mut Ui, c: &mut Compose, least: f32, out: &mut Vec<Do>) -> Shown {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let t = now(&ctx);
        if has(&ctx, c.ui.body_id) && self.popup.is_none() {
            match self.ahead(&ctx, |e| meaning(e).is_some()).and_then(|e| meaning(&e)) {
                Some(Mean::Edit(e)) if !c.plain || matches!(e, Edit::Undo | Edit::Redo | Edit::All) => e.apply(&ctx, c, t),
                Some(Mean::Copy(cut)) => {
                    self.copy(&ctx, c);
                    if cut && c.ui.sel.0 < c.ui.sel.1 {
                        Edit::Type(c.ui.sel, String::new()).apply(&ctx, c, t);
                    }
                }
                Some(Mean::Paste(s)) => self.paste(&ctx, c, &s, false, t),
                Some(Mean::PastePlain) => {
                    let s = crate::sys::clipboard_text(&ctx).unwrap_or_default();
                    self.paste(&ctx, c, &s, true, t);
                }
                Some(Mean::Link) if !c.plain => out.push(Do::Link),
                Some(Mean::Spell) => c.ui.spell = self.s.spellcheck,
                // in a list Tab moves the item, else it goes on to "Send" as in Gmail
                Some(Mean::Tab(back)) => {
                    if c.rich.is_list(&c.body, c.ui.sel).is_some() {
                        Edit::Indent(if back { -1 } else { 1 }).apply(&ctx, c, t);
                    } else {
                        c.focus = if !back { 6 } else if c.inline { 1 } else { 2 };
                        ctx.request_repaint();
                    }
                }
                _ => {}
            }
        }

        // (Shift+Enter stays in a quote)
        let soft = ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.shift)));
        let before = c.body.clone();
        let base = Rc::new(looks(&pal, c, &before, &c.rich.at, c.rich.end));
        let shown = {
            let mut body = std::mem::take(&mut c.body);
            // (egui asks for the same text more than once)
            let last = std::cell::RefCell::new((before.clone(), base));
            let looks_of = |text: &str| {
                let mut last = last.borrow_mut();
                if last.0 != text {
                    let (at, end) = c.rich.mapped(&before, text, None);
                    *last = (text.to_string(), Rc::new(looks(&pal, c, text, &at, end)));
                }
                last.1.clone()
            };
            let w = ui.available_width();
            let shown = crate::edit::editor(ui, &mut body, FontId::new(13.0, family(0, false)), "body", &looks_of, |t| t.frame(Frame::NONE).margin(Margin::ZERO).desired_width(w).desired_rows(1).min_size(vec2(0.0, least)).lock_focus(true));
            c.body = body;
            shown
        };
        let id = shown.response.id;
        if c.ui.body_id != Some(id) {
            // (shown for the first time, here: egui would put the cursor at the end of it all,
            // which is in the mail that's answered)
            people::select(&ctx, id, c.ui.sel);
        }
        c.ui.body_id = Some(id);
        people::hold_keys(&ctx, id);
        if c.focus == 3 {
            c.focus = 0;
            people::select(&ctx, id, c.ui.sel);
            shown.response.request_focus();
            ctx.request_repaint();
        }
        let mut sel = people::selection(&ctx, id).unwrap_or(c.ui.sel);
        if c.body != before {
            if let Some(k) = c.rich.changed(&before, &mut c.body, Some(sel.1), soft) {
                sel = (k, k);
                people::select(&ctx, id, sel);
            }
            c.touch(t);
            c.ui.picture = None;
            ctx.request_repaint();
        } else if sel != c.ui.sel {
            // somewhere else: what's typed there looks like the text around it
            c.rich.typing = None;
            c.ui.picture = None;
        }
        c.ui.sel = sel;
        let spot = if sel.0 < sel.1 { shown.lines(sel.0..sel.1).last().map(|(x, y)| pos2(x.min, *y)) } else { shown.caret.map(|r| r.left_bottom()) };
        if let Some(p) = spot {
            let r = ui.clip_rect();
            c.ui.sel_at = Some(pos2(p.x, p.y.clamp(r.top(), r.bottom().max(r.top())) + 8.0));
        }
        c.ui.history.note(&c.body, &c.rich, (sel.1, sel.0), t);

        if self.s.spellcheck && c.body == before {
            for (a, b) in crate::spell::misspelled(&c.body, &c.own_parts(), Some(sel.1)) {
                for (x, y) in shown.lines(a..b) {
                    wavy(ui.painter(), x, y + 3.0, pal.red);
                }
            }
        }
        self.pictures_ui(ui, c, &shown);
        self.link_ui(ui, c, &shown, out);
        self.text_menu(&shown, c, out);
        shown
    }

    /// The pictures in the text, and the sizes for the one that's selected.
    fn pictures_ui(&mut self, ui: &mut Ui, c: &mut Compose, shown: &Shown) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let t = now(&ctx);
        for (i, r) in &shown.pictures {
            let Some(p) = c.rich.picture_at(*i) else { continue };
            let key = format!("cid:{}:{}", c.key, p.cid);
            if !self.images.known(&key) {
                if let Some(f) = c.files.iter().find(|f| f.cid == p.cid && f.from.is_none()) {
                    self.images.provide(&key, f.data.to_vec());
                }
            }
            match self.images.get(&key) {
                Some((tex, _)) => {
                    self.images.play(&key);
                    egui::Image::new((tex.id(), r.size())).paint_at(ui, *r);
                }
                None => {
                    ui.painter().rect_filled(*r, 0.0, pal.chip);
                }
            }
            if ui.interact(*r, Id::new(("picture", c.id, *i)), Sense::click()).on_hover_cursor(egui::CursorIcon::Default).clicked() {
                c.ui.picture = Some(*i);
                c.ui.sel = (*i, i + 1);
                people::select(&ctx, shown.response.id, c.ui.sel);
                shown.response.request_focus();
            }
            if c.ui.picture != Some(*i) {
                continue;
            }
            ui.painter().rect_stroke(r.expand(1.0), 0.0, Stroke::new(2.0, pal.accent), StrokeKind::Outside);
            // "Small | Best fit | Original size | Remove", as Gmail has it
            let real = c.files.iter().find(|f| f.cid == p.cid).and_then(|f| picture_size(&f.data));
            let mut size = None;
            let mut gone = false;
            egui::Area::new(Id::new(("picture_menu", c.id))).fixed_pos(pos2(r.left(), r.bottom().min(ui.clip_rect().bottom()) + 6.0)).order(egui::Order::Tooltip).show(&ctx, |ui| {
                Frame::popup(ui.style()).corner_radius(4.0).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (name, most) in [("Small", 200.0), ("Best fit", FIT), ("Original size", f32::INFINITY)] {
                            if ui.add_enabled(real.is_some(), egui::Button::new(RichText::new(name).color(pal.link)).frame(false)).clicked() {
                                size = real.map(|s| fit(s, most));
                            }
                            ui.label(RichText::new("|").color(pal.line));
                        }
                        if ui.add(egui::Button::new(RichText::new("Remove").color(pal.link)).frame(false)).clicked() {
                            gone = true;
                        }
                    });
                });
            });
            if let Some((w, h)) = size {
                c.rich.set_picture(&mut c.body, (*i, i + 1), &Picture { w, h, ..p });
                c.touch(t);
                shown.response.request_focus();
                ctx.request_repaint();
            } else if gone {
                Edit::Type((*i, i + 1), String::new()).apply(&ctx, c, t);
            }
            break;
        }
    }

    /// Where a link goes, under it, while the cursor is in it.
    fn link_ui(&mut self, ui: &Ui, c: &mut Compose, shown: &Shown, out: &mut Vec<Do>) {
        let (at, end) = c.ui.sel;
        if at != end || !shown.response.has_focus() && !c.ui.hold || self.popup.is_some() || shown.response.changed() {
            return;
        }
        let Some((a, b, url)) = c.rich.link_span(at).filter(|l| l.0 <= at && at <= l.1) else { return };
        let Some((x, y)) = shown.lines(a..b).last().copied() else { return };
        if !ui.clip_rect().y_range().contains(y) {
            return;
        }
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let mut unlink = false;
        let layer = Self::link_menu(c.id);
        egui::Area::new(layer.id).fixed_pos(pos2(x.min, y + 8.0)).order(layer.order).show(&ctx, |ui| {
            Frame::popup(ui.style()).corner_radius(4.0).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new("Go to link:").color(pal.text));
                    let g = crate::bidi::truncated(ui.painter(), &url, font(14.0), pal.link, 230.0);
                    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::click());
                    ui.painter().galley(r.min, g, pal.link);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(&url).clicked() {
                        out.push(Do::Go(url.clone()));
                    }
                    for name in ["Change", "Remove"] {
                        ui.label(RichText::new("|").color(pal.line));
                        if ui.add(egui::Button::new(RichText::new(name).color(pal.link)).frame(false)).clicked() {
                            if name == "Change" { out.push(Do::Link) } else { unlink = true }
                        }
                    }
                });
            });
        });
        if unlink {
            Edit::Unlink.apply(&ctx, c, now(&ctx));
        }
    }

    /// Right click in the text: spelling, then cut, copy and paste.
    fn text_menu(&mut self, shown: &Shown, c: &mut Compose, out: &mut Vec<Do>) {
        let pal = self.pal;
        let ctx = shown.response.ctx.clone();
        let t = now(&ctx);
        let spell = self.s.spellcheck;
        let (a, b) = c.ui.sel;
        let mut edit = None;
        let mut paste = None;
        let mut copy = false;
        // (by keyboard: for the word the cursor is in, or the next one that's wrong)
        let mut first = false;
        let mut b = b;
        if std::mem::take(&mut c.ui.spell) {
            let wrong = crate::spell::misspelled(&c.body, &c.own_parts(), None);
            if let Some(&(from, to)) = wrong.iter().find(|w| w.1 >= b).or(wrong.first()) {
                (first, b, c.ui.sel) = (true, to, (to, to));
                people::select(&ctx, shown.response.id, c.ui.sel);
                c.ui.spell_at = shown.lines(from..to).first().map(|(x, y)| pos2(x.min, y + 6.0));
                Menu::open_id(&ctx, Menu::default_response_id(&shown.response));
            } else {
                self.toast("No misspelled words found.", None);
            }
        }
        let word = if spell && shown.response.context_menu_opened() { crate::spell::wrong_word_at(&c.body, b) } else { None };
        let word = word.filter(|w| c.own_parts().iter().any(|p| p.0 <= w.0 && w.1 <= p.1));
        if shown.response.secondary_clicked() || !shown.response.context_menu_opened() {
            c.ui.spell_at = None;
        }
        let place = Menu::context_menu(&shown.response);
        let menu = if let Some(at) = c.ui.spell_at { place.at_position(at) } else { place }.show(|ui| {
            crate::theme::menu_pad(ui);
            ui.set_min_width(230.0);
            if let Some((a, b, word)) = word {
                let sugg = crate::spell::suggestions(&word);
                if sugg.is_empty() {
                    crate::widgets::menu_note(ui, RichText::new("No spelling suggestions").color(pal.faint));
                }
                for s in sugg {
                    let r = ui.button(wt(ui, RichText::new(&s).font(bold(14.0))));
                    if std::mem::take(&mut first) {
                        r.request_focus();
                    }
                    if chosen(ui, &r) {
                        edit = Some(Edit::Type((a, b), s));
                    }
                }
                ui.separator();
                if ui.menu_btn("Add to dictionary") {
                    crate::spell::add(&word);
                }
                if ui.menu_btn("Ignore") {
                    crate::spell::ignore(&word);
                }
                ui.separator();
            }
            if ui.menu_keys(a < b, "Cut", "Ctrl+X") {
                copy = true;
                edit = Some(Edit::Type((a, b), String::new()));
            }
            if ui.menu_keys(a < b, "Copy", "Ctrl+C") {
                copy = true;
            }
            if ui.menu_keys(true, "Paste", "Ctrl+V") {
                paste = Some(false);
            }
            if ui.menu_keys(true, "Paste without formatting", "Ctrl+Shift+V") {
                paste = Some(true);
            }
            if ui.menu_keys(true, "Select all", "Ctrl+A") {
                edit = Some(Edit::All);
            }
            if !c.plain {
                ui.separator();
                if ui.menu_keys(true, "Link…", "Ctrl+K") {
                    out.push(Do::Link);
                }
            }
        });
        c.ui.menu |= menu.is_some();
        if copy {
            self.copy(&ctx, c);
        }
        if let Some(plain) = paste {
            match crate::sys::clipboard_text(&ctx) {
                Some(s) => self.paste(&ctx, c, &s, plain, t),
                None => {
                    self.paste_picture = true;
                    shown.response.request_focus();
                }
            }
        }
        if let Some(e) = edit {
            e.apply(&ctx, c, t);
        }
    }

    /// The mail it answers or forwards, folded or not, and the files.
    fn under_ui(&mut self, ui: &mut Ui, c: &mut Compose, out: &mut Vec<Do>) {
        let pal = self.pal;
        let t = now(ui.ctx());
        let top = ui.cursor().top();
        if c.quote_html.is_some() || c.quote_text.is_some() {
            ui.add_space(6.0);
            let (mut edit, mut back) = (false, false);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (_, b) = ui.allocate_exact_size(vec2(26.0, 13.0), Sense::click());
                if crate::widgets::dots(ui, b, c.show_quote, pal.panel, pal.text) {
                    back = true;
                    // it comes into the text, where it can be changed and answered in between; what
                    // would lose its looks there is only shown
                    edit = !c.show_quote && c.can_unfold();
                    c.show_quote = !c.show_quote && !edit;
                }
                if c.show_quote {
                    let link = |ui: &mut Ui, text: &str, tip: &str| ui.add(egui::Button::new(RichText::new(text).size(12.0).color(pal.dim)).frame(false).min_size(vec2(0.0, 13.0))).tip(tip).clicked();
                    edit |= link(ui, "Edit", "Make it part of your text, to change it or answer in between");
                    if link(ui, "Remove", "Send without the quoted message") {
                        (c.quote_html, c.quote_text, c.show_quote) = (None, None, false);
                        back = true;
                        c.touch(t);
                    }
                }
            });
            // (one goes on writing where the cursor is)
            if let Some(id) = c.ui.body_id.filter(|_| edit || back) {
                people::select(ui.ctx(), id, c.ui.sel);
                ui.memory_mut(|m| m.request_focus(id));
                ui.ctx().request_repaint();
            }
            if edit {
                c.unfold();
            } else if c.show_quote {
                ui.add_space(6.0);
                if let Some(m) = self.quote(c) {
                    self.body_ui(ui, &m, 0.0, 0.0);
                }
            }
        }
        let files: Vec<Part> = c.files.iter().filter(|f| f.is_file()).cloned().collect();
        if !files.is_empty() || c.ui.loading > 0 {
            ui.add_space(10.0);
        }
        let w = ui.available_width();
        for f in &files {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
            ui.painter().rect_filled(r, CornerRadius::same(2), if pal.dark { pal.chip } else { pal.row_read });
            let size = if f.from.is_some() && f.size == 0 { String::new() } else { format!("({}K)", crate::widgets::thousands(f.size.max(f.data.len() as u64).div_ceil(1024) as u32)) };
            let sg = crate::bidi::no_wrap(ui.painter(), &size, bold(13.0), pal.dim);
            let g = crate::bidi::truncated(ui.painter(), &f.name, bold(13.0), pal.link, (w - sg.size().x - 60.0).max(40.0));
            let gx = r.left() + 8.0;
            let gw = g.size().x;
            ui.painter().galley(pos2(gx, r.center().y - g.size().y / 2.0), g, pal.link);
            ui.painter().galley(pos2(gx + gw + 6.0, r.center().y - sg.size().y / 2.0), sg, pal.dim);
            let xr = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(24.0, 24.0));
            let x = crate::widgets::icon_at(ui, xr, Id::new(("part_x", c.id, f.id)), icon::CLOSE, "Remove attachment", 12.0, pal.dim, pal.hover);
            if x.clicked() {
                out.push(Do::Remove(f.id));
            } else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(format!("Open {}", f.name)).clicked() {
                out.push(Do::Open(f.id));
            }
            ui.add_space(4.0);
            if c.ui.show_files && f.id == files[files.len() - 1].id {
                c.ui.show_files = false;
                ui.scroll_to_rect(r.expand(6.0), None);
            }
        }
        if c.ui.loading > 0 {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(16.0).color(pal.accent));
                ui.label(RichText::new("Attaching…").size(13.0).color(pal.dim));
            });
        }
        c.ui.under = ui.cursor().top() - top;
    }

    /// The quoted mail as a message, to show it like one.
    fn quote(&mut self, c: &mut Compose) -> Option<Arc<Message>> {
        let have = c.files.iter().filter(|f| !f.is_file() && f.from.is_none()).count();
        let html = c.quote_html.as_ref();
        let text = c.quote_text.as_ref();
        let print = html.or(text).map_or(0, |q| q.as_ptr() as u64 ^ ((q.len() as u64) << 20) ^ have as u64);
        if c.ui.quote.as_ref().is_none_or(|q| q.0 != print) {
            let id = format!("quote:{}", c.key);
            self.bodies.remove(&id);
            let part = |f: &Part| Attachment { id: String::new(), filename: f.name.clone(), mime: f.mime.clone(), size: f.size, content_id: Some(f.cid.clone()), inline: true, data: Some(f.data.to_vec()), charset: String::new() };
            let attachments = c.files.iter().filter(|f| !f.is_file() && f.from.is_none()).map(part).collect();
            c.ui.quote = Some((print, Arc::new(Message { id, html: html.cloned(), text: text.cloned(), attachments, ..Default::default() })));
        }
        c.ui.quote.as_ref().map(|q| q.1.clone())
    }

    /// The formatting bar.
    fn format_bar(&mut self, ui: &mut Ui, c: &mut Compose, edits: &mut Vec<Edit>) {
        let pal = self.pal;
        let r = ui.max_rect();
        let bar = Rect::from_min_max(pos2(r.left(), r.top() + 4.0), pos2(r.right(), r.top() + 40.0));
        ui.painter().rect_filled(bar, CornerRadius::same(18), if pal.dark { pal.chip } else { pal.row_read });
        let n = Now {
            bits: c.rich.active(&c.body, c.ui.sel),
            line: c.rich.line_at(&c.body, c.ui.sel.0),
            list: c.rich.is_list(&c.body, c.ui.sel),
            undo: c.ui.history.can_undo(),
            redo: c.ui.history.can_redo(),
        };
        // what doesn't fit is behind the ▾ at the end
        let room = bar.width() - 20.0;
        let mut x = 0.0;
        let all: f32 = BAR_TOOLS.iter().map(|t| t.width()).sum();
        let some = if all <= room { room } else { room - 28.0 };
        let mut k = BAR_TOOLS.iter().take_while(|t| {
            x += t.width();
            x <= some
        }).count();
        while k > 0 && BAR_TOOLS[k - 1] == Tool::Gap {
            k -= 1;
        }
        let mut open = false;
        let mut row = ui.new_child(UiBuilder::new().id_salt("format").max_rect(bar.shrink2(vec2(10.0, 4.0))).layout(Layout::left_to_right(Align::Center)));
        row.spacing_mut().item_spacing.x = 0.0;
        for t in &BAR_TOOLS[..k] {
            tool_ui(&mut row, &pal, *t, &n, edits, &mut open);
        }
        if k < BAR_TOOLS.len() {
            let more = tool(&mut row, &pal, 28.0, "More formatting options", false, true, |p, r, c| triangle(p, r.center(), c));
            open |= above(&more)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let had = edits.len();
                        for t in BAR_TOOLS[k..].iter().skip_while(|t| **t == Tool::Gap) {
                            tool_ui(ui, &pal, *t, &n, edits, &mut false);
                        }
                        if edits.len() > had {
                            ui.close();
                        }
                    });
                })
                .is_some();
        }
        c.ui.menu |= open;
    }

    /// The row with "Send" and everything that can be put into a message.
    fn send_row(&mut self, ui: &mut Ui, c: &mut Compose, edits: &mut Vec<Edit>, out: &mut Vec<Do>) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let r = ui.max_rect();
        let mut row = ui.new_child(UiBuilder::new().id_salt("send_row").max_rect(Rect::from_min_max(pos2(r.left(), r.top() + 6.0), pos2(r.right(), r.top() + 44.0))).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut row;
        ui.spacing_mut().item_spacing.x = 0.0;
        if has(&ctx, c.ui.send_id) {
            // (from "Send" on, Tab goes through the buttons)
            if let Some(Event::Key { modifiers, .. }) = self.ahead(&ctx, |e| is_key(e, &[Key::Tab])) {
                if modifiers.shift {
                    c.focus = 3;
                } else {
                    ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::Next));
                }
                ctx.request_repaint();
            }
        }
        let busy = c.ui.send_after;
        let g = crate::bidi::no_wrap(ui.painter(), if busy { "Sending…" } else { "Send" }, crate::theme::medium(14.0), pal.main_text);
        let (sr, send) = ui.allocate_exact_size(vec2(g.size().x + 32.0, 36.0), Sense::click());
        let (mr, more) = ui.allocate_exact_size(vec2(30.0, 36.0), Sense::click());
        c.ui.send_id = Some(send.id);
        if c.focus == 6 {
            c.focus = 0;
            send.request_focus();
            ctx.request_repaint();
        }
        ctx.memory_mut(|m| m.set_focus_lock_filter(send.id, egui::EventFilter { tab: true, escape: true, ..Default::default() }));
        // (a gradient goes through both halves)
        let [from, to] = pal.main;
        let middle = crate::ground::way(from, to)(sr.width() / (sr.width() + mr.width()));
        for (r, resp, round, fill) in [(sr, &send, CornerRadius { nw: 18, sw: 18, ne: 0, se: 0 }, [from, middle]), (mr, &more, CornerRadius { nw: 0, sw: 0, ne: 18, se: 18 }, [middle, to])] {
            crate::ground::bar(ui.painter(), r, round, if resp.hovered() { fill.map(|c| mix(c, pal.main_text, 0.1)) } else { fill });
        }
        ui.painter().vline(sr.right(), sr.top() + 8.0..=sr.bottom() - 8.0, Stroke::new(1.0, pal.main_text.gamma_multiply(0.45)));
        ui.painter().galley(pos2(sr.left() + 18.0, sr.center().y - g.size().y / 2.0), g, pal.main_text);
        triangle(ui.painter(), mr.center() - vec2(1.0, 0.0), pal.main_text);
        if send.has_focus() {
            ui.painter().rect_stroke(sr.union(mr).expand(2.0), CornerRadius::same(20), Stroke::new(2.0, pal.text), StrokeKind::Outside);
        }
        if send.tip("Send (Ctrl+Enter)").clicked() && !busy {
            out.push(Do::Send);
        }
        let more = more.tip("More send options");
        above(&more).show(|ui| {
            crate::theme::menu_pad(ui);
            ui.set_min_width(200.0);
            if ui.menu_btn(wt(ui, format!("{}  Schedule send", icon::SCHEDULE))) {
                out.push(Do::Schedule);
            }
        });
        ui.add_space(6.0);
        let answer = c.kind != Kind::New && c.thread.is_some();
        if self.s.send_archive && answer && r.width() > 500.0 {
            if crate::widgets::outline(ui, "Send & archive", Some(icon::ARCHIVE), pal.line, pal.text).tip("Send, then take the conversation out of the inbox").clicked() {
                out.push(Do::SendArchive);
            }
            ui.add_space(4.0);
        }
        // (a narrow card keeps the ones used most; the others are in ⋮)
        let wide = r.width() > 430.0;
        let (links, bars, files) = (r.width() > 292.0, r.width() > 262.0, r.width() > 228.0);
        let mut menu = false;
        if bars && !c.plain {
            let on = self.s.format_bar;
            let (br, b) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
            if on || lit(&b) {
                ui.painter().circle_filled(br.center(), 17.0, if on { pal.nav_on } else { pal.hover });
            }
            ui.painter().text(br.center(), Align2::CENTER_CENTER, icon::FORMAT, icon_font(15.0), if on { pal.nav_on_text } else { pal.dim });
            if b.tip("Formatting options").clicked() {
                self.s.format_bar = !on;
                self.s.save();
            }
        }
        if files && icon_btn(ui, icon::ATTACH, "Attach files", 15.0, pal.dim).clicked() {
            out.push(Do::Attach);
        }
        if links && !c.plain && icon_btn(ui, icon::LINK, "Insert link (Ctrl+K)", 15.0, pal.dim).clicked() {
            out.push(Do::Link);
        }
        let smile = icon_btn(ui, icon::SMILE, "Insert emoji", 15.0, pal.dim);
        let mut picked = None;
        let was = Menu::is_id_open(&ctx, Menu::default_response_id(&smile));
        let shown = above(&smile).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            picked = self.pick_emoji(ui, smile.clicked() || !was);
            // (with Shift it stays open, for more of them)
            if picked.is_some() && !ui.input(|i| i.modifiers.shift) {
                ui.close();
            }
        });
        menu |= shown.is_some();
        if let Some(e) = picked {
            edits.push(Edit::Type(c.ui.sel, e));
            self.emoji_find.clear();
        }
        if wide && !c.plain && icon_btn(ui, icon::PICTURE, "Insert photo", 15.0, pal.dim).clicked() {
            out.push(Do::Photos);
        }
        let sigs: Vec<(String, String)> = self.accts.iter().filter_map(|a| self.s.signature.get(&a.info.email).filter(|s| !s.trim().is_empty()).map(|s| (a.info.email.clone(), s.clone()))).collect();
        if wide {
            let pen = icon_btn(ui, icon::SIGN, "Insert signature", 15.0, pal.dim);
            menu |= above(&pen).show(|ui| self.signature_menu(ui, c, &sigs, out)).is_some();
        }
        let dots = icon_btn(ui, icon::MORE_V, "More options", 15.0, pal.dim);
        menu |= above(&dots)
            .show(|ui| {
                crate::theme::menu_pad(ui);
                ui.set_min_width(230.0);
                if choice(ui, &pal, self.s.compose_full, "Default to full screen", font(14.0), 32.0) {
                    self.s.compose_full = !self.s.compose_full;
                    self.s.save();
                    if !c.inline {
                        c.maximized = self.s.compose_full;
                    }
                }
                ui.separator();
                if !files && choice(ui, &pal, false, "Attach files", font(14.0), 32.0) {
                    out.push(Do::Attach);
                }
                if !bars && !c.plain && choice(ui, &pal, self.s.format_bar, "Formatting options", font(14.0), 32.0) {
                    self.s.format_bar = !self.s.format_bar;
                    self.s.save();
                }
                if !links && !c.plain && choice(ui, &pal, false, "Insert link", font(14.0), 32.0) {
                    out.push(Do::Link);
                }
                if !wide && !c.plain && choice(ui, &pal, false, "Insert photo", font(14.0), 32.0) {
                    out.push(Do::Photos);
                }
                if choice(ui, &pal, c.plain, "Plain text mode", font(14.0), 32.0) {
                    c.plain = !c.plain;
                    if c.plain {
                        edits.push(Edit::Plain);
                    }
                }
                if choice(ui, &pal, false, "Print", font(14.0), 32.0) {
                    out.push(Do::Print);
                }
                if choice(ui, &pal, self.s.spellcheck, "Check spelling", font(14.0), 32.0) {
                    self.s.spellcheck = !self.s.spellcheck;
                    self.s.save();
                }
                ui.separator();
                if !wide {
                    submenu(ui, "Signature", |ui| self.signature_menu(ui, c, &sigs, out));
                }
                self.templates_menu(ui, out);
            })
            .is_some();
        c.ui.menu |= menu;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_btn(ui, icon::DELETE, "Discard draft (Ctrl+Shift+D)", 17.0, pal.dim).clicked() {
                out.push(Do::Discard);
            }
            if c.inline && !c.saved_note.is_empty() {
                self.saved_note(ui, c, (ui.available_width() - 12.0).max(10.0));
            }
        });
    }

    /// "Draft saved", or why it isn't.
    fn saved_note(&self, ui: &mut Ui, c: &Compose, w: f32) {
        let g = crate::bidi::truncated(ui.painter(), &c.saved_note, font(12.0), self.pal.faint, w);
        let cut = g.elided;
        let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, self.pal.faint);
        if cut {
            resp.tip(&c.saved_note);
        }
    }

    fn signature_menu(&mut self, ui: &mut Ui, c: &mut Compose, sigs: &[(String, String)], out: &mut Vec<Do>) {
        let pal = self.pal;
        crate::theme::menu_pad(ui);
        ui.set_min_width(230.0);
        let t = now(ui.ctx());
        if choice(ui, &pal, false, "Manage signatures", font(14.0), 32.0) {
            out.push(Do::Signatures);
        }
        ui.separator();
        let there = c.signed();
        if choice(ui, &pal, !there, "No signature", font(14.0), 32.0) && there {
            c.set_signature("");
            c.touch(t);
        }
        for (email, sig) in sigs {
            if choice(ui, &pal, there && c.sig == *sig, email, font(14.0), 32.0) {
                c.set_signature(sig);
                c.touch(t);
            }
        }
    }

    fn templates_menu(&mut self, ui: &mut Ui, out: &mut Vec<Do>) {
        let pal = self.pal;
        let names: Vec<String> = self.local.templates.iter().map(|t| t.name.clone()).collect();
        let pad = |ui: &mut Ui| {
            crate::theme::menu_pad(ui);
            ui.set_min_width(210.0);
        };
        submenu(ui, "Templates", |ui| {
            pad(ui);
            crate::widgets::menu_note(ui, if names.is_empty() { RichText::new("No saved templates").color(pal.faint) } else { RichText::new("Insert template").size(12.0).color(pal.faint) });
            for (i, name) in names.iter().enumerate() {
                if ui.menu_btn(wt(ui, name.as_str())) {
                    out.push(Do::Template(i));
                }
            }
            ui.separator();
            ui.menu_button("Save draft as template", |ui| {
                pad(ui);
                if ui.menu_btn("Save as new template") {
                    out.push(Do::SaveTemplate(None));
                }
                if !names.is_empty() {
                    ui.separator();
                    crate::widgets::menu_note(ui, RichText::new("Overwrite template").size(12.0).color(pal.faint));
                    for (i, name) in names.iter().enumerate() {
                        if ui.menu_btn(wt(ui, name.as_str())) {
                            out.push(Do::SaveTemplate(Some(i)));
                        }
                    }
                }
            });
            if !names.is_empty() {
                ui.menu_button("Delete template", |ui| {
                    pad(ui);
                    for (i, name) in names.iter().enumerate() {
                        if ui.menu_btn(wt(ui, name.as_str())) {
                            out.push(Do::DeleteTemplate(i));
                        }
                    }
                });
            }
        });
    }

    fn tools_height(&self, c: &Compose) -> f32 {
        SEND + if self.s.format_bar && !c.plain { TOOLS } else { 0.0 }
    }

    /// Both toolbars, at `r`.
    fn toolbars(&mut self, ui: &mut Ui, c: &mut Compose, r: Rect, out: &mut Vec<Do>) {
        let ctx = ui.ctx().clone();
        let t = now(&ctx);
        c.ui.tools = Some(r);
        let was = std::mem::take(&mut c.ui.menu);
        let mut edits = vec![];
        let mut top = r.top();
        if self.s.format_bar && !c.plain {
            let mut child = ui.new_child(UiBuilder::new().id_salt("tools").max_rect(Rect::from_min_size(r.min, vec2(r.width(), TOOLS))));
            self.format_bar(&mut child, c, &mut edits);
            top += TOOLS;
        }
        let mut child = ui.new_child(UiBuilder::new().id_salt("bottom").max_rect(Rect::from_min_max(pos2(r.left(), top), r.max)));
        self.send_row(&mut child, c, &mut edits, out);
        // a menu was closed with nothing picked: back to the text
        if was && !c.ui.menu && edits.is_empty() && self.popup.is_none() && ctx.memory(|m| m.focused()).is_none() {
            c.focus = 3;
            ctx.request_repaint();
        }
        for e in edits {
            e.apply(&ctx, c, t);
        }
    }

    /// What's shown under a link in the text.
    fn link_menu(id: u64) -> egui::LayerId {
        egui::LayerId::new(egui::Order::Tooltip, Id::new(("link_menu", id)))
    }

    /// Before a message is drawn: whether what's selected stays marked though the keyboard is
    /// somewhere else.
    fn hold_selection(&mut self, ctx: &Context, c: &mut Compose) {
        let at = ctx.input(|i| (i.pointer.any_down() || i.pointer.any_released()).then(|| i.pointer.interact_pos())).flatten();
        let on_tools = at.is_some_and(|p| c.ui.tools.is_some_and(|r| r.contains(p)));
        // (a click on what's shown under a link takes the focus from the text before it counts)
        let under = Self::link_menu(c.id);
        let on_link = at.is_some_and(|p| ctx.memory(|m| m.areas().visible_last_frame(&under) && m.area_rect(under.id).is_some_and(|r| r.contains(p))));
        c.ui.hold = c.ui.menu || on_tools || on_link || matches!(&self.popup, Some(Popup::Link { compose, .. }) if *compose == c.id);
        c.ui.had_menu = Menu::is_any_open(ctx);
    }

    /// The keyboard stays with a message while one works in it: after a click on one of its
    /// buttons, in one of its menus or on nothing at all, typing goes on where it was. (Otherwise
    /// the next letter would be a shortcut that archives the mail behind it.)
    fn hold_focus(&self, ctx: &Context, c: &mut Compose, layer: egui::LayerId, r: Rect) {
        let menu = Menu::is_any_open(ctx);
        if self.popup.is_some() || self.preview.is_some() {
            return;
        }
        if let Some(p) = ctx.input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed())) {
            let window = |l: egui::LayerId| self.composes.iter().any(|o| l.id == Id::new(("compose", o.id)));
            c.ui.mine = match ctx.layer_id_at(p) {
                Some(l) if l == layer => r.contains(p),
                // (the window itself isn't one of those)
                None => layer.order == egui::Order::Background && r.contains(p),
                // (in a menu)
                Some(l) if menu && l.order == egui::Order::Foreground && !window(l) => c.ui.mine,
                // (what's shown under a link or a picture)
                Some(l) if l == Self::link_menu(c.id) || l.id == Id::new(("picture_menu", c.id)) => true,
                _ => false,
            };
        }
        match ctx.memory(|m| m.focused()) {
            Some(f) if Self::in_message(c, f) => {
                // (a click elsewhere only takes the focus away when the button comes up)
                c.ui.mine |= ctx.input(|i| !i.pointer.any_down() && !i.pointer.any_released());
                let is = |id: Option<Id>| id == Some(f);
                c.ui.last = if is(c.ui.boxes[1]) { 1 } else if is(c.ui.boxes[2]) { 4 } else if is(c.ui.boxes[3]) { 5 } else if is(c.ui.subject_id) { 2 } else { 3 };
            }
            None if c.ui.mine && c.focus == 0 && c.ui.focus.is_none() && !c.minimized && !menu && !c.ui.menu && ctx.input(|i| !i.pointer.any_down()) => {
                c.focus = c.ui.last.max(1);
                ctx.request_repaint();
            }
            _ => {}
        }
    }

    /// The keys that mean the same in every box of a message (after the boxes had theirs).
    fn message_keys(&mut self, ctx: &Context, c: &mut Compose, out: &mut Vec<Do>) {
        let mine = ctx.memory(|m| m.focused()).is_some_and(|f| Self::in_message(c, f));
        if !mine {
            return;
        }
        c.ui.used = now(ctx);
        if self.popup.is_some() || c.ui.had_menu || Menu::is_any_open(ctx) || !self.later.is_empty() {
            return;
        }
        let shift = Modifiers::CTRL | Modifiers::SHIFT;
        let hit = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(shift, Key::F) && !c.inline {
            c.ui.pick_from = true;
            ctx.request_repaint();
        }
        if !ctx.input(|i| i.modifiers.shift) {
            for (k, by) in [(Key::Period, 1), (Key::Comma, -1)] {
                if hit(Modifiers::CTRL, k) {
                    out.push(Do::Next(by));
                }
            }
        }
        if hit(shift, Key::C) {
            (c.show_cc, c.focus) = (true, 4);
            ctx.request_repaint();
        }
        if hit(shift, Key::B) {
            (c.show_bcc, c.focus) = (true, 5);
            ctx.request_repaint();
        }
        if hit(shift, Key::D) {
            out.push(Do::Discard);
        }
        if hit(Modifiers::CTRL, Key::Enter) && !c.ui.send_after {
            out.push(Do::Send);
        }
        // (with Shift only the keyboard goes back to the mail; the message stays)
        let back = hit(Modifiers::SHIFT, Key::Escape);
        if back || hit(Modifiers::NONE, Key::Escape) {
            c.ui.mine = false;
            if c.inline || back {
                ctx.memory_mut(|m| {
                    if let Some(f) = m.focused() {
                        m.surrender_focus(f);
                    }
                });
            } else {
                out.push(Do::Close);
            }
        }
    }

    // -------------------------------------------------------------- windows

    /// The floating windows, docked at the bottom right like Gmail's: the first one at the right.
    pub fn compose_windows(&mut self, ctx: &Context) {
        let screen = ctx.content_rect();
        let wins: Vec<(u64, bool, bool, f64)> = self.composes.iter().filter(|c| !c.inline && !c.closing).map(|c| (c.id, c.minimized, c.maximized && !c.minimized, c.ui.used)).collect();
        if wins.is_empty() {
            return;
        }
        let wide = W.min(screen.width() - 32.0);
        let width = |min: bool| if min { SMALL.min(wide) } else { wide } + 16.0;
        // as many as there's room for, the ones worked on last first; the others are in a list
        let docked: Vec<&(u64, bool, bool, f64)> = wins.iter().filter(|w| !w.2).collect();
        let total: f32 = docked.iter().map(|w| width(w.1)).sum();
        let mut room = screen.width() - 16.0 - if total > screen.width() - 16.0 { 56.0 } else { 0.0 };
        let mut by_use = docked.clone();
        by_use.sort_by(|a, b| b.3.total_cmp(&a.3));
        let mut shown: Vec<u64> = vec![];
        for w in by_use {
            if width(w.1) <= room || shown.is_empty() {
                room -= width(w.1);
                shown.push(w.0);
            }
        }
        let mut right = screen.right() - 16.0;
        let mut out: Vec<(u64, Do)> = vec![];
        for w in docked.iter().filter(|w| shown.contains(&w.0)) {
            let size = if w.1 { vec2(width(true) - 16.0, BAR) } else { vec2(wide, H.min(screen.height() - 72.0)) };
            let r = Rect::from_min_size(pos2(right - size.x, screen.bottom() - size.y), size);
            self.lend(w.0, |app, c| app.window(ctx, c, r, &mut out));
            right -= size.x + 16.0;
        }
        let hidden: Vec<u64> = docked.iter().filter(|w| !shown.contains(&w.0)).map(|w| w.0).collect();
        if !hidden.is_empty() {
            self.more_windows(ctx, right, &hidden);
        }
        // in full screen, one, over everything else
        if let Some(w) = wins.iter().filter(|w| w.2).max_by(|a, b| a.3.total_cmp(&b.3)) {
            let size = vec2((screen.width() - 128.0).clamp(320.0, 1100.0), (screen.height() - 80.0).max(300.0));
            let r = Rect::from_center_size(screen.center(), size);
            self.lend(w.0, |app, c| app.window(ctx, c, r, &mut out));
        }
        for (id, d) in out {
            self.do_compose(id, d);
        }
    }

    /// Ctrl+. and Ctrl+,: from one message window to the next (or into the first or last one).
    pub fn next_compose(&mut self, from: Option<u64>, by: i32) {
        let all: Vec<u64> = self.composes.iter().filter(|c| !c.inline && !c.closing).map(|c| c.id).collect();
        let n = all.len() as i32;
        if n == 0 {
            return;
        }
        let at = from.and_then(|id| all.iter().position(|x| *x == id)).map_or(if by > 0 { -1 } else { n }, |k| k as i32);
        let to = all[(at + by).rem_euclid(n) as usize];
        if let Some(c) = self.composes.iter_mut().find(|c| Some(c.id) == from && c.id != to) {
            // (in full screen it would cover the other one)
            (c.ui.mine, c.maximized) = (false, false);
        }
        self.into_compose(to);
    }

    /// The keyboard goes to this message.
    fn into_compose(&mut self, id: u64) {
        let t = now(&self.ctx);
        // (or the one it's in now would take it for its own again)
        self.ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        if let Some(c) = self.composes.iter_mut().find(|c| c.id == id) {
            (c.minimized, c.ui.used, c.focus) = (false, t, c.ui.last.max(1));
            if c.ui.last == 0 && !c.to.is_empty() {
                c.focus = 3;
            }
        }
        self.ctx.request_repaint();
    }

    /// Esc in the list: into the message that was worked on last, if its window is open.
    pub fn last_compose(&mut self) -> bool {
        let last = self.composes.iter().filter(|c| !c.inline && !c.closing && !c.minimized).max_by(|a, b| a.ui.used.total_cmp(&b.ui.used)).map(|c| c.id);
        if let Some(id) = last {
            self.into_compose(id);
        }
        last.is_some()
    }

    /// The windows there's no room for: a tab with how many, and a menu to get at them.
    fn more_windows(&mut self, ctx: &Context, right: f32, hidden: &[u64]) {
        let pal = self.pal;
        let names: Vec<(u64, String)> = self.composes.iter().filter(|c| hidden.contains(&c.id)).map(|c| (c.id, c.title())).collect();
        egui::Area::new(Id::new("compose_more")).fixed_pos(pos2(right - 48.0, ctx.content_rect().bottom() - 36.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(48.0, 36.0), Sense::click());
            crate::ground::bar(ui.painter(), r, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, pal.bar);
            ui.painter().text(r.center() - vec2(9.0, 0.0), Align2::CENTER_CENTER, icon::CHAT, icon_font(14.0), pal.dim);
            ui.painter().text(r.center() + vec2(11.0, 0.0), Align2::CENTER_CENTER, hidden.len(), bold(13.0), pal.text);
            let resp = resp.tip("More messages being written");
            Menu::menu(&resp).show(|ui| {
                crate::theme::menu_pad(ui);
                ui.set_min_width(220.0);
                for (id, name) in &names {
                    if ui.menu_btn(wt(ui, name)) {
                        let t = now(ui.ctx());
                        if let Some(c) = self.composes.iter_mut().find(|c| c.id == *id) {
                            (c.minimized, c.ui.used, c.focus) = (false, t, 3);
                        }
                    }
                }
            });
        });
    }

    fn window(&mut self, ctx: &Context, c: &mut Compose, r: Rect, all: &mut Vec<(u64, Do)>) {
        let pal = self.pal;
        let (min, max) = (c.minimized, c.maximized && !c.minimized);
        let mut out = vec![];
        let id = Id::new(("compose", c.id));
        // (in full screen what's behind it is dimmed, and a click there is the way back)
        let area = if max { ctx.content_rect() } else { r };
        self.hold_selection(ctx, c);
        let shown = egui::Area::new(id).fixed_pos(area.min).order(egui::Order::Foreground).constrain(false).fade_in(false).show(ctx, |ui| {
            let (back, behind) = ui.allocate_exact_size(area.size(), Sense::click());
            if max {
                ui.painter().rect_filled(back, 0.0, Color32::from_black_alpha(110));
            }
            // (what's clicked in the window but on nothing isn't for what's behind it)
            ui.interact(r, id.with("in"), Sense::click());
            let round = |bottom: u8| CornerRadius { nw: 8, ne: 8, sw: bottom, se: bottom };
            let corners = round(if max { 8 } else { 0 });
            ui.painter().add(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if pal.dark { 160 } else { 70 }) }.as_shape(r, corners));
            ui.painter().rect_filled(r, corners, pal.panel);
            self.title_bar(ui, c, Rect::from_min_size(r.min, vec2(r.width(), BAR)), round(0), &mut out);
            if min {
                return behind;
            }
            let inner = Rect::from_min_max(pos2(r.left() + 16.0, r.top() + BAR), pos2(r.right() - 16.0, r.bottom()));
            let mut top = ui.new_child(UiBuilder::new().id_salt("fields").max_rect(inner));
            top.set_clip_rect(r.intersect(ui.clip_rect()));
            self.fields(&mut top, c, &mut out);
            let tools = self.tools_height(c);
            let y = top.cursor().top() + 6.0;
            let mid = Rect::from_min_max(pos2(inner.left(), y), pos2(r.right() - 4.0, (r.bottom() - tools).max(y + 40.0)));
            let mut text = ui.new_child(UiBuilder::new().id_salt("text").max_rect(mid));
            text.set_clip_rect(mid.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical().id_salt(("body", c.id)).max_height(mid.height()).auto_shrink([false, false]).show(&mut text, |ui| {
                ui.set_width(inner.width());
                ui.spacing_mut().item_spacing.y = 0.0;
                self.text_ui(ui, c, (mid.height() - c.ui.under - 6.0).max(80.0), &mut out);
                self.under_ui(ui, c, &mut out);
            });
            self.toolbars(ui, c, Rect::from_min_max(pos2(inner.left(), r.bottom() - tools), pos2(inner.right(), r.bottom())), &mut out);
            behind
        });
        if max && shown.inner.clicked() && !c.ui.menu {
            c.maximized = false;
        }
        if !min {
            self.message_keys(ctx, c, &mut out);
        }
        self.hold_focus(ctx, c, shown.response.layer_id, r);
        if shown.response.contains_pointer() && ctx.input(|i| i.pointer.any_pressed()) {
            c.ui.used = now(ctx);
        }
        // a new window comes up from below
        if !max {
            let t = crate::anim::appear(ctx, id);
            if t < 1.0 {
                ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::from_translation(vec2(0.0, (1.0 - t) * 40.0)));
            } else {
                ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::IDENTITY);
            }
        } else {
            ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::IDENTITY);
        }
        all.extend(out.into_iter().map(|d| (c.id, d)));
    }

    fn title_bar(&mut self, ui: &mut Ui, c: &mut Compose, bar: Rect, round: CornerRadius, out: &mut Vec<Do>) {
        let pal = self.pal;
        let resp = ui.interact(bar, Id::new(("compose_bar", c.id)), Sense::click());
        crate::ground::bar(ui.painter(), bar, round, pal.bar);
        let max = c.maximized && !c.minimized;
        let mut x = bar.right() - 22.0;
        for (k, ic, tip) in [(0, icon::CLOSE, "Save & close (Esc)"), (1, if max { icon::SHRINK } else { icon::EXPAND }, if max { "Exit full screen" } else { "Full screen" }), (2, icon::MINIMIZE, if c.minimized { "Restore" } else { "Minimize" })] {
            let r = Rect::from_center_size(pos2(x, bar.center().y), vec2(28.0, 28.0));
            if crate::widgets::icon_at(ui, r, Id::new(("compose_btn", c.id, k)), ic, tip, if k == 1 { 11.0 } else { 14.0 }, pal.dim, pal.hover).clicked() {
                match k {
                    0 => out.push(Do::Close),
                    1 => (c.maximized, c.minimized, c.focus) = (!max, false, 3),
                    _ => (c.minimized, c.focus) = (!c.minimized, if c.minimized { 3 } else { 0 }),
                }
            }
            x -= 28.0;
        }
        let mut room = x + 10.0 - bar.left() - 16.0;
        if !c.saved_note.is_empty() && !c.minimized {
            let g = crate::bidi::truncated(ui.painter(), &c.saved_note, font(12.0), pal.faint, room * 0.6);
            let r = Rect::from_min_size(pos2(bar.left() + 16.0 + room - g.size().x, bar.center().y - g.size().y / 2.0), g.size());
            room -= g.size().x + 12.0;
            let cut = g.elided;
            ui.painter().galley(r.min, g, pal.faint);
            if cut {
                ui.interact(r, Id::new(("compose_note", c.id)), Sense::hover()).tip(&c.saved_note);
            }
        }
        let g = crate::bidi::truncated(ui.painter(), c.title(), medium(14.0), pal.text, room.max(40.0));
        ui.painter().galley(pos2(bar.left() + 16.0, bar.center().y - g.size().y / 2.0), g, pal.text);
        if resp.clicked() {
            (c.minimized, c.focus) = (!c.minimized, if c.minimized { 3 } else { 0 });
        }
    }

    // -------------------------------------------------------------- replies

    /// A reply being written under the message it answers.
    pub fn reply_card(&mut self, ui: &mut Ui, id: u64) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let mut out = vec![];
        ui.add_space(8.0);
        let left = ui.cursor().left();
        let full = ui.available_width();
        let info = self.acct().map(|a| a.info.clone()).unwrap_or_default();
        let dot = Rect::from_center_size(pos2(left + 36.0, ui.cursor().top() + 20.0), vec2(40.0, 40.0));
        crate::widgets::avatar(ui, &mut self.images, dot, &info.name, &info.email, &info.picture);
        let w = (full - 72.0 - 24.0).max(280.0);
        let top = ui.cursor().top();
        let spot = Rect::from_min_size(pos2(left + 72.0, top), vec2(w, f32::INFINITY));
        let shadow = ui.painter().add(egui::Shape::Noop);
        let mut card = ui.new_child(UiBuilder::new().id_salt(("reply", id)).max_rect(spot).layout(Layout::top_down(Align::Min)));
        let bottom = self
            .lend(id, |app, c| {
                app.hold_selection(&ctx, c);
                let inner = Rect::from_min_max(pos2(spot.left() + 14.0, top + 8.0), pos2(spot.right() - 14.0, f32::INFINITY));
                let mut ui = card.new_child(UiBuilder::new().id_salt("in").max_rect(inner).layout(Layout::top_down(Align::Min)));
                let ui = &mut ui;
                ui.spacing_mut().item_spacing.y = 0.0;
                // what kind of answer it is, who gets it, and "pop out"
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    app.kind_menu(ui, c, &mut out);
                    let fw = ui.available_width() - 34.0;
                    ui.allocate_ui_with_layout(vec2(fw, 32.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(fw);
                        app.fields(ui, c, &mut out);
                    });
                    if icon_btn(ui, icon::OPEN, "Pop out reply", 14.0, pal.dim).clicked() {
                        out.push(Do::PopOut(false));
                    }
                });
                ui.add_space(8.0);
                let shown = app.text_ui(ui, c, 96.0, &mut out);
                app.under_ui(ui, c, &mut out);
                ui.add_space(8.0);
                // the toolbars stay in view while the text above them is long
                let h = app.tools_height(c);
                let natural = ui.cursor().top();
                let clip = ui.clip_rect();
                let y = natural.min(clip.bottom() - h).max(top + 90.0).min(natural);
                let strip = Rect::from_min_max(pos2(spot.left() + 1.0, y), pos2(spot.right() - 1.0, y + h));
                ui.interact(strip, Id::new(("reply_strip", id)), Sense::click());
                ui.painter().rect_filled(strip, CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, pal.panel);
                if y < natural {
                    ui.painter().hline(strip.x_range(), y, Stroke::new(1.0, pal.line));
                }
                app.toolbars(ui, c, Rect::from_min_max(pos2(inner.left(), y), pos2(inner.right(), y + h)), &mut out);
                // (and the cursor stays above them)
                if let Some(r) = shown.caret.filter(|_| shown.moved) {
                    ui.scroll_to_rect(Rect::from_min_max(r.min - vec2(0.0, 6.0), r.max + vec2(0.0, h + 10.0)), None);
                }
                app.message_keys(&ctx, c, &mut out);
                let end = natural + h;
                app.hold_focus(&ctx, c, ui.layer_id(), Rect::from_min_max(spot.min, pos2(spot.right(), end)).intersect(ui.clip_rect()));
                // a new reply opens under the messages: bring it into view
                if c.ui.reveal > 0 {
                    c.ui.reveal -= 1;
                    ui.scroll_to_rect(Rect::from_min_max(pos2(spot.left(), top - 16.0), pos2(spot.right(), end + 16.0)), Some(Align::BOTTOM));
                    ctx.request_repaint();
                }
                end
            })
            .unwrap_or(top);
        let r = Rect::from_min_max(spot.min, pos2(spot.right(), bottom));
        let round = CornerRadius::same(8);
        let dark = |a: u8| Color32::from_black_alpha(if pal.dark { a.saturating_mul(2) } else { a });
        let mut shapes: Vec<egui::Shape> = [(1, 2, 0, 70), (1, 3, 1, 34)].iter().map(|s| egui::epaint::Shadow { offset: [0, s.0], blur: s.1, spread: s.2, color: dark(s.3) }.as_shape(r, round).into()).collect();
        shapes.push(egui::Shape::rect_filled(r, round, pal.panel));
        if pal.dark {
            shapes.push(egui::Shape::rect_stroke(r, round, Stroke::new(1.0, pal.line), StrokeKind::Inside));
        }
        ui.painter().set(shadow, egui::Shape::Vec(shapes));
        ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + full, bottom)), Sense::hover());
        for d in out {
            self.do_compose(id, d);
        }
    }

    /// Reply, Reply to all or Forward: the menu at the start of a reply card.
    fn kind_menu(&mut self, ui: &mut Ui, c: &Compose, out: &mut Vec<Do>) {
        let pal = self.pal;
        let ic = |k: Kind| match k {
            Kind::Forward => icon::FORWARD,
            Kind::ReplyAll => icon::REPLY_ALL,
            _ => icon::REPLY,
        };
        let (r, resp) = ui.allocate_exact_size(vec2(48.0, 32.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r.shrink2(vec2(2.0, 0.0)), CornerRadius::same(4), pal.hover);
        }
        ui.painter().text(r.center() - vec2(7.0, 0.0), Align2::CENTER_CENTER, ic(c.kind), icon_font(15.0), pal.dim);
        triangle(ui.painter(), r.center() + vec2(12.0, 0.0), pal.dim);
        let resp = resp.tip("Type of response");
        let many = self.answered(c).is_some_and(|m| m.to.len() + m.cc.len() > 1);
        let found = self.answered(c).is_some();
        Menu::menu(&resp).show(|ui| {
            crate::theme::menu_pad(ui);
            ui.set_min_width(220.0);
            for (k, name) in [(Kind::Reply, "Reply"), (Kind::ReplyAll, "Reply to all"), (Kind::Forward, "Forward")] {
                if found && (k != Kind::ReplyAll || many) && ui.menu_btn(wt(ui, format!("{}  {name}", ic(k)))) {
                    out.push(Do::Kind(k));
                }
            }
            ui.separator();
            if ui.menu_btn("Edit subject") {
                out.push(Do::PopOut(true));
            }
            if ui.menu_btn(wt(ui, format!("{}  Pop out reply", icon::OPEN))) {
                out.push(Do::PopOut(false));
            }
        });
    }

    /// The message a reply is to, if its conversation is here.
    fn answered(&self, c: &Compose) -> Option<&Message> {
        let a = self.accts.iter().find(|a| a.info.email == c.from.email)?;
        let there = a.threads.get(c.thread.as_ref()?).and_then(|t| t.messages.iter().find(|m| m.id == c.answers));
        there.or_else(|| self.sends.iter().map(|s| &s.msg).find(|m| m.id == c.answers))
    }

    // -------------------------------------------------------------- what's done about it

    pub fn do_compose(&mut self, id: u64, d: Do) {
        let t = now(&self.ctx);
        let ctx = self.ctx.clone();
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        match d {
            Do::Send => self.try_send(id, false),
            Do::SendArchive => self.try_send(id, true),
            Do::Schedule => {
                if self.recipients_ok(id) {
                    self.popup = Some(Popup::Schedule { compose: id, pick: None });
                }
            }
            Do::Close => self.close_compose(id),
            Do::Discard => self.discard(id),
            Do::PopOut(subject) => {
                let full = self.s.compose_full;
                let c = &mut self.composes[p];
                (c.inline, c.minimized, c.maximized, c.ui.used) = (false, false, full, t);
                c.focus = if subject { 2 } else { 3 };
                // (its boxes are other ones in there)
                (c.ui.body_id, c.ui.subject_id, c.ui.send_id, c.ui.boxes, c.ui.people_open) = Default::default();
            }
            Do::Attach => self.pick_files(id, false),
            Do::Photos => self.pick_files(id, true),
            Do::Remove(part) => {
                let c = &mut self.composes[p];
                c.files.retain(|f| f.id != part);
                c.touch(t);
            }
            Do::Open(part) => {
                let Some(f) = self.composes[p].files.iter().find(|f| f.id == part).cloned() else { return };
                let from = self.composes[p].from.email.clone();
                self.open_part(&from, f);
            }
            Do::From(i) => self.change_from(id, i),
            Do::Next(by) => self.next_compose(Some(id), by),
            Do::Kind(kind) => {
                let Some(m) = self.answered(&self.composes[p]).cloned() else { return };
                let c = &mut self.composes[p];
                c.set_kind(&m, kind);
                c.ui.people_open = kind == Kind::Forward;
                c.touch(t);
                self.fetch_missing(id);
            }
            Do::Link => {
                let c = &self.composes[p];
                let sel = c.ui.sel;
                // in a link: that one is changed
                let (sel, url) = match c.rich.link_span(sel.0) {
                    Some((a, b, u)) if a <= sel.0 && sel.1 <= b => ((a, b), u),
                    _ => (sel, String::new()),
                };
                let text: String = c.body.chars().skip(sel.0).take(sel.1 - sel.0).collect();
                let one = !text.trim().contains(char::is_whitespace);
                let url = if url.is_empty() && one && (text.starts_with("http") || text.starts_with("www.") || crate::mime::web_words(&text).len() == 1) { text.trim().to_string() } else { url };
                self.popup_at = c.ui.sel_at;
                self.popup = Some(Popup::Link { compose: id, sel, text, url, first: true });
            }
            Do::Go(url) => self.acts.push(Act::Link(url)),
            Do::Template(i) => self.insert_template(id, i),
            Do::SaveTemplate(None) => self.popup = Some(Popup::SaveTemplate { compose: id, name: String::new() }),
            Do::SaveTemplate(Some(i)) => {
                if let Some(name) = self.local.templates.get(i).map(|t| t.name.clone()) {
                    self.popup = Some(Popup::Confirm { title: "Overwrite template", text: format!("This will overwrite the saved text for \"{name}\". Are you sure you want to proceed?"), ok: "Save".into(), act: Act::SaveTemplate { compose: id, name, replace: Some(i) } });
                }
            }
            Do::DeleteTemplate(i) => {
                if let Some(name) = self.local.templates.get(i).map(|t| t.name.clone()) {
                    self.popup = Some(Popup::Confirm { title: "Delete template", text: format!("The template \"{name}\" will be gone for good. Are you sure you want to proceed?"), ok: "Delete".into(), act: Act::DeleteTemplate(name) });
                }
            }
            Do::Print => {
                let c = &self.composes[p];
                let mut m = c.as_message("print");
                for a in &mut m.attachments {
                    a.data = c.files.iter().find(|f| f.id.to_string() == a.id && !f.data.is_empty()).map(|f| f.data.to_vec());
                }
                let t = crate::model::Thread { subject: c.subject.clone(), messages: vec![m], ..Default::default() };
                let from = Address { name: c.from.name.clone(), email: c.from.email.clone() };
                self.print_thread(&t, &from);
            }
            Do::Signatures => {
                (self.settings_tab, self.settings_to) = (0, "Signature:");
                self.acts.push(Act::Settings);
                let c = &mut self.composes[p];
                c.minimized = !c.inline;
            }
        }
        ctx.request_repaint();
    }

    /// Another account to send it from. Conversations and drafts are separate in every account.
    fn change_from(&mut self, id: u64, i: usize) {
        let t = now(&self.ctx);
        let Some(info) = self.accts.get(i).map(|a| a.info.clone()) else { return };
        let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        if c.from.email == info.email {
            return;
        }
        if c.waiting() {
            // (they come from the old account)
            self.toast("One moment, its files are still being downloaded. Try again.", None);
            self.fetch_missing(id);
            return;
        }
        let old = std::mem::take(&mut c.draft);
        let was = std::mem::replace(&mut c.from, info.sender());
        c.thread = None;
        // (an unchanged signature is replaced; one that was taken out stays out)
        if c.sig.is_empty() || c.signed() {
            c.set_signature(&sig);
        }
        c.touch(t);
        old.discard();
        self.delete_draft(&was.email, old);
        self.learn_contacts(&info.email);
    }

    /// Saves the message as a template (its subject, and its text without the signature).
    pub fn save_template(&mut self, id: u64, name: String, replace: Option<usize>) {
        let Some(c) = self.composes.iter().find(|c| c.id == id) else { return };
        let n = c.own_text().trim_end().chars().count();
        let (body, rich) = c.rich.slice(&c.body, (0, n));
        let t = crate::local::Template { name: name.clone(), subject: c.subject.clone(), body, rich };
        self.local_change(|l| match replace.filter(|i| *i < l.templates.len()) {
            Some(i) => l.templates[i] = t,
            None => {
                l.templates.retain(|x| x.name != t.name);
                l.templates.push(t);
            }
        });
        self.toast(format!("Template \"{name}\" saved."), None);
    }

    /// Puts a template in at the cursor (and its subject, if there's none yet).
    fn insert_template(&mut self, id: u64, i: usize) {
        let Some(tpl) = self.local.templates.get(i).cloned() else { return };
        let (t, ctx) = (now(&self.ctx), self.ctx.clone());
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        if c.subject.trim().is_empty() {
            c.subject = tpl.subject.clone();
        }
        // (not into the signature or the mail that's answered)
        let own = c.own_parts();
        if !own.iter().any(|p| p.0 <= c.ui.sel.0 && c.ui.sel.1 <= p.1) {
            c.ui.sel = (c.ui.sel.0.min(own[0].1), c.ui.sel.1.min(own[0].1));
        }
        Edit::Insert(tpl.body, tpl.rich).apply(&ctx, c, t);
        c.touch(t);
    }

    /// "Insert link", under the text it's for: what it says there, and where it goes.
    pub fn link_box(&mut self, ui: &mut Ui, p: &mut Popup, enter: bool, keep: &mut bool) {
        let Popup::Link { compose, sel, text, url, first } = p else { return };
        let pal = self.pal;
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let mut go = enter;
        for (ic, hint, salt) in [(icon::WORDS, "Text", "link_text"), (icon::LINK, "Type or paste a link", "link_url")] {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 34.0), Sense::hover());
                ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, icon_font(14.0), pal.dim);
                let last = salt == "link_url";
                let value = if last { &mut *url } else { &mut *text };
                let b = crate::edit::text_edit(ui, value, font(14.0), false, salt, |t| t.desired_width(250.0).hint_text(hint).margin(Margin::symmetric(10, 7)));
                // (the one there's something to write in)
                if *first && last != text.is_empty() {
                    b.request_focus();
                }
                if last {
                    let ready = !url.trim().is_empty();
                    let g = crate::bidi::no_wrap(ui.painter(), "Apply", medium(14.0), if ready { pal.link } else { pal.faint });
                    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 32.0), if ready { Sense::click() } else { Sense::hover() });
                    if ready && (resp.hovered() || resp.has_focus()) {
                        ui.painter().rect_filled(r, CornerRadius::same(16), pal.hover);
                    }
                    ui.painter().galley(r.center() - g.size() / 2.0, g, pal.link);
                    go |= resp.clicked();
                    ui.add_space(4.0);
                }
            });
        }
        *first = false;
        if go && !url.trim().is_empty() {
            self.set_link(*compose, *sel, text, url);
            *keep = false;
        }
    }

    /// Puts that link into the text.
    pub fn set_link(&mut self, id: u64, sel: (usize, usize), label: &str, url: &str) {
        let (t, ctx) = (now(&self.ctx), self.ctx.clone());
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        let url = url.trim();
        let full = if url.is_empty() || url.contains("://") || url.starts_with("mailto:") || url.starts_with("tel:") {
            url.to_string()
        } else if url.contains('@') && !url.contains('/') {
            format!("mailto:{url}")
        } else {
            format!("https://{url}")
        };
        let label = if label.trim().is_empty() { url } else { label };
        let end = c.rich.set_link(&mut c.body, sel, label, &full);
        c.ui.sel = (end, end);
        if let Some(b) = c.ui.body_id {
            people::select(&ctx, b, c.ui.sel);
        }
        c.focus = 3;
        c.touch(t);
    }

    // -------------------------------------------------------------- files

    fn pick_files(&mut self, id: u64, pictures: bool) {
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        if self.asking.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        c.ui.loading += 1;
        self.ask(move || match crate::sys::ask_files(pictures) {
            Ok(paths) => Ev::Files { compose: id, inline: pictures, files: paths.into_iter().map(read_file).collect() },
            Err(e) => Ev::Files { compose: id, inline: pictures, files: vec![Err((String::new(), format!("Couldn't ask for files: {e}")))] },
        });
    }

    /// Reads files in the background and attaches them. `inline`: pictures go into the text.
    pub fn attach(&mut self, id: u64, paths: Vec<PathBuf>, inline: bool) {
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        c.ui.loading += 1;
        // (also when the window is closed right away: the message isn't complete without them)
        self.hub.must(move || Ev::Files { compose: id, inline, files: paths.into_iter().map(read_file).collect() });
    }

    /// The files are read.
    pub fn files_read(&mut self, id: u64, inline: bool, files: Vec<Result<Part, (String, String)>>) {
        let (t, ctx) = (now(&self.ctx), self.ctx.clone());
        let mut wrong = vec![];
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        c.ui.loading = c.ui.loading.saturating_sub(1);
        for f in files {
            match f {
                Err((name, why)) if name.is_empty() => wrong.push(why),
                Err((name, why)) => wrong.push(format!("\"{name}\" {why}")),
                Ok(p) if c.size() + p.data.len() > MAX_FILES => wrong.push(format!("\"{}\" wasn't attached: a message can have 25 MB of attachments at most, all together. For bigger files, share a link.", p.name)),
                Ok(p) => {
                    if inline && is_picture(&p) && !c.plain {
                        put_picture(&ctx, c, p, t);
                    } else {
                        c.files.push(p);
                        c.ui.show_files = true;
                    }
                    c.touch(t);
                }
            }
        }
        let go = c.ui.loading == 0 && std::mem::take(&mut c.ui.send_after);
        if !wrong.is_empty() {
            let why = wrong.join("\n\n");
            if go {
                // (it was to be sent: whoever thinks it's out has to know, wherever they look)
                let (to, id) = (c.to_names(), c.id);
                self.not_sent(id, &to, &why);
            }
            self.popup = Some(Popup::Error { title: "Not everything was attached".into(), text: why });
        } else if go {
            let archive = self.composes.iter().any(|c| c.id == id && c.archive_after);
            self.try_send(id, archive);
        }
    }

    /// The message that files dropped or pasted into the window go to: the one being written in,
    /// else the one used last, else a new one.
    fn file_target(&mut self) -> Option<u64> {
        let open = |c: &&Compose| !c.closing && !c.minimized && (!c.inline || c.thread.is_some() && c.thread == self.open);
        let last = self.composes.iter().filter(open).max_by(|a, b| a.ui.used.total_cmp(&b.ui.used)).map(|c| c.id);
        if let Some(id) = self.writing().or(last) {
            return Some(id);
        }
        self.acct()?;
        let n = self.composes.len();
        self.new_message();
        self.composes.get(n).map(|c| c.id)
    }

    /// Files dragged onto the window or copied in Explorer, and pictures from the clipboard.
    pub fn dropped_and_pasted(&mut self) {
        let (files, mut images) = self.ctx.input(|i| {
            let f: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            let p: Vec<egui::ColorImage> = i.events.iter().filter_map(|e| if let Event::PasteImage(p) = e { Some(egui::ColorImage::new(p.size(), p.pixels().to_vec())) } else { None }).collect();
            (f, p)
        });
        if !files.is_empty() {
            if let Some(id) = self.file_target() {
                self.attach(id, files, false);
            }
        }
        let open = self.composes.iter().any(|c| !c.closing && !c.minimized && (!c.inline || c.thread == self.open));
        // copied files (a message has to be open: pasting in the list shouldn't start one)
        let copied = crate::backend::pasted_files();
        if !copied.is_empty() && open {
            if let Some(id) = self.file_target() {
                self.attach(id, copied, true);
            }
        }
        if std::mem::take(&mut self.paste_picture) && !crate::sys::headless() {
            if let Ok(p) = arboard::Clipboard::new().and_then(|mut b| b.get_image()) {
                images.push(egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.bytes));
            }
        }
        if !images.is_empty() && open {
            let Some(id) = self.file_target() else { return };
            let files = images.iter().filter_map(png).map(|b| Ok(Part::new("image.png", "image/png", b))).collect();
            if let Some(c) = self.composes.iter_mut().find(|c| c.id == id) {
                c.ui.loading += 1;
            }
            self.files_read(id, true, files);
        }
        // where the files will land
        if self.ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let pal = self.pal;
            let r = self.ctx.content_rect();
            let p = self.ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("drop_hint")));
            p.rect_filled(r, 0.0, Color32::from_black_alpha(120));
            let b = Rect::from_center_size(r.center(), vec2(360.0, 120.0));
            p.rect_filled(b, CornerRadius::same(16), pal.panel);
            p.rect_stroke(b.shrink(6.0), CornerRadius::same(12), Stroke::new(2.0, pal.accent), StrokeKind::Inside);
            p.text(b.center() - vec2(0.0, 16.0), Align2::CENTER_CENTER, icon::ATTACH, icon_font(26.0), pal.accent);
            p.text(b.center() + vec2(0.0, 20.0), Align2::CENTER_CENTER, if open { "Drop files to attach them" } else { "Drop files to send them in a new message" }, bold(14.0), pal.text);
        }
    }

    /// Opens a message's file in its own app (a copy of it).
    fn open_part(&mut self, email: &str, f: Part) {
        let api = self.accts.iter().find(|a| a.info.email == email).and_then(|a| a.api.clone());
        let acct = email.to_string();
        self.hub.must(move || {
            let res = match (&f.from, api) {
                (None, _) => Ok(f.data.to_vec()),
                (Some((m, a)), Some(api)) => api.attachment(m, a),
                _ => Err(crate::auth::REAUTH.to_string()),
            };
            Ev::Bytes { acct, key: String::new(), res, purpose: Purpose::Open(f.name) }
        });
    }

    /// Starts downloading the files a message still lacks, so they're there in time.
    pub fn fetch_missing(&mut self, id: u64) {
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        // (the files of a message that's on its way are here)
        for k in 0..self.composes[p].files.len() {
            let there = self.composes[p].files[k].from.as_ref().and_then(|(msg, att)| self.part_of(msg, att));
            if let Some(there) = there {
                let f = &mut self.composes[p].files[k];
                (f.data, f.size, f.from) = (there.data, there.size, there.from);
            }
        }
        let c = &self.composes[p];
        let Some(api) = self.accts.iter().find(|a| a.info.email == c.from.email).and_then(|a| a.api.clone()) else { return };
        for f in c.files.iter().filter(|f| f.from.is_some()) {
            let (api, part, (msg, att)) = (api.clone(), f.id, f.from.clone().unwrap_or_default());
            self.hub.run(move || Ev::Attached { compose: id, part, res: api.attachment(&msg, &att) });
        }
    }
}

fn png(p: &egui::ColorImage) -> Option<Vec<u8>> {
    let rgba: Vec<u8> = p.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_raw(p.size()[0] as u32, p.size()[1] as u32, rgba)?.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// A file to attach, or its name and what's wrong with it.
fn read_file(path: PathBuf) -> Result<Part, (String, String)> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let wrong = |why: &str| Err((name.clone(), why.to_string()));
    match std::fs::metadata(&path) {
        Err(e) => return wrong(&crate::save::unread(&e)),
        Ok(m) if m.is_dir() => return wrong("is a folder. Zip it first (right-click > Compress to ZIP file), then attach the zip."),
        Ok(m) if m.len() > MAX_FILES as u64 => return wrong("is larger than 25 MB, the most Gmail can send. Share a link to it instead."),
        Ok(_) => {}
    }
    #[cfg(test)]
    if name.contains("slowly") {
        std::thread::sleep(std::time::Duration::from_millis(1200));
    }
    match std::fs::read(&path) {
        Ok(data) => Ok(Part::new(&name, crate::mime::mime_for(&name), data)),
        Err(e) => wrong(&crate::save::unread(&e)),
    }
}
