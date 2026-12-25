//! Selecting and copying the text of a mail, in any direction. (egui can't do that where letters
//! were put in another order to be drawn, as they are in Hebrew.)
//!
//! Every letter of a mail has a number, in the order it's read; a selection goes from one number
//! to another. That way it stays where it is when the window gets narrower.

use crate::layout::Laid;
use crate::render::Fmt;
use egui::text::LayoutJob;
use egui::{Color32, Event, Id, Key, Modifiers, PointerButton, Pos2, Rect, Response, Ui, Vec2};
use std::ops::Range;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// Drawn over the text, so it can be read on any color a mail has.
pub const COLOR: Color32 = Color32::from_rgba_premultiplied(18, 50, 89, 89);

/// Letters next to each other that look the same and are read in the same direction.
#[derive(Clone, Debug)]
pub struct Span {
    pub x: (f32, f32),
    /// which letters of its line
    pub letters: Range<usize>,
    pub rtl: bool,
    pub link: Option<usize>,
    pub look: Arc<Fmt>,
}

/// A line of text, as it's drawn and as it's read.
#[derive(Clone, Debug)]
pub struct TextLine {
    pub rect: Rect,
    /// the letters as egui draws them, and where
    pub jobs: Vec<(Pos2, LayoutJob)>,
    /// backgrounds of words, and lines under or through them
    pub under: Vec<(Rect, Color32)>,
    pub over: Vec<(Rect, Color32)>,
    pub text: String,
    /// how wide every letter is
    pub wide: Vec<f32>,
    /// from left to right
    pub spans: Vec<Span>,
    /// spaces at its end that aren't drawn
    pub tail: usize,
    /// its paragraph (0: it isn't part of the text), and whether nothing of that follows without
    /// a new line
    pub para: usize,
    pub hard: bool,
    /// the number of its first letter, and those of its whole paragraph (see `Laid::new`)
    pub start: usize,
    pub whole: Range<usize>,
}

impl TextLine {
    pub fn new(rect: Rect) -> TextLine {
        TextLine { rect, jobs: vec![], under: vec![], over: vec![], text: String::new(), wide: vec![], spans: vec![], tail: 0, para: 0, hard: false, start: 0, whole: 0..0 }
    }

    pub fn shift(&mut self, d: Vec2) {
        self.rect = self.rect.translate(d);
        self.jobs.iter_mut().for_each(|j| j.0 += d);
        self.under.iter_mut().chain(&mut self.over).for_each(|r| r.0 = r.0.translate(d));
        self.spans.iter_mut().for_each(|s| s.x = (s.x.0 + d.x, s.x.1 + d.x));
    }

    fn end(&self) -> usize {
        self.start + self.wide.len()
    }

    /// Where the letters `r` of a span are.
    fn part(&self, s: &Span, r: Range<usize>) -> (f32, f32) {
        let width = |r: Range<usize>| self.wide[r].iter().sum::<f32>();
        let (a, b) = (width(s.letters.start..r.start), width(r));
        if s.rtl { (s.x.1 - a - b, s.x.1 - a) } else { (s.x.0 + a, s.x.0 + a + b) }
    }

    /// The letter whose edge is nearest to `x`.
    fn nearest(&self, x: f32) -> usize {
        let far = |s: &&Span| (s.x.0 - x).max(x - s.x.1).max(0.0);
        let Some(s) = self.spans.iter().min_by(|a, b| far(a).total_cmp(&far(b))) else { return self.start };
        let mut at = if s.rtl { s.x.1 - x } else { x - s.x.0 };
        for i in s.letters.clone() {
            // (a sign that belongs to the one before it isn't a place of its own)
            if at < self.wide[i] / 2.0 && self.wide[i] > 0.0 {
                return self.start + i;
            }
            at -= self.wide[i];
        }
        self.start + s.letters.end
    }

    /// The marks to draw where the letters with these numbers are.
    pub fn marks(&self, sel: &Range<usize>) -> Vec<Rect> {
        let (a, b) = (sel.start.max(self.start) - self.start, sel.end.min(self.end()).max(self.start) - self.start);
        let mut out: Vec<Rect> = vec![];
        for s in &self.spans {
            let r = s.letters.start.max(a)..s.letters.end.min(b);
            if r.start >= r.end {
                continue;
            }
            let (x0, x1) = self.part(s, r);
            match out.last_mut() {
                Some(l) if (l.right() - x0).abs() < 0.5 => l.max.x = x1,
                _ => out.push(Rect::from_x_y_ranges(x0..=x1, self.rect.y_range())),
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Letter,
    Word,
    Paragraph,
}

#[derive(Clone, Debug)]
pub struct Sel {
    /// where it began, and where it goes to now
    from: Range<usize>,
    to: Range<usize>,
    by: By,
    /// when and where the button went down, and how often in a row
    press: (f64, Pos2, u32),
}

impl Sel {
    pub fn range(&self) -> Range<usize> {
        self.from.start.min(self.to.start)..self.from.end.max(self.to.end)
    }
}

/// The line nearest to a place, and the letter in it.
fn at(laid: &Laid, p: Pos2) -> Option<(&TextLine, usize)> {
    let far = |t: &&TextLine| {
        let r = t.rect;
        let (x, y) = ((r.left() - p.x).max(p.x - r.right()).max(0.0), (r.top() - p.y).max(p.y - r.bottom()).max(0.0));
        // the line the pointer is beside counts before those above and below it
        y * 1000.0 + x
    };
    let line = laid.lines().min_by(|a, b| far(a).total_cmp(&far(b)))?;
    Some((line, line.nearest(p.x)))
}

/// The word or the paragraph a letter is in.
fn grown(t: &TextLine, n: usize, by: By) -> Range<usize> {
    match by {
        By::Letter => n..n,
        By::Paragraph => t.whole.clone(),
        By::Word => {
            let k = n - t.start;
            let mut from = 0;
            for w in t.text.split_word_bounds() {
                let to = from + w.chars().count();
                if k < to || to == t.wide.len() {
                    return t.start + from..t.start + to;
                }
                from = to;
            }
            n..n
        }
    }
}

/// The whole text.
pub fn all(laid: &Laid) -> Option<Sel> {
    let (from, to) = (laid.lines().next()?.start, laid.lines().map(|t| t.end()).max()?);
    Some(Sel { from: from..from, to: to..to, by: By::Letter, press: (0.0, Pos2::ZERO, 0) })
}

/// Which mail text was clicked last.
fn active() -> Id {
    Id::new("mail_text")
}

pub fn mouse(ui: &Ui, resp: &Response, laid: &Laid, o: Vec2, sel: &mut Option<Sel>) {
    let (down, pressed, p, time, shift) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed(), i.pointer.interact_pos(), i.time, i.modifiers.shift));
    let Some(p) = p else { return };
    if pressed {
        let mine = resp.contains_pointer() && ui.clip_rect().contains(p);
        // (a menu on top of it is no reason to forget what's selected)
        let above = ui.ctx().layer_id_at(p).is_some_and(|l| l != ui.layer_id());
        if !mine {
            if !above {
                *sel = None;
                ui.data_mut(|d| if d.get_temp::<Id>(active()) == Some(resp.id) { d.remove::<Id>(active()) });
            }
            return;
        }
        ui.data_mut(|d| d.insert_temp(active(), resp.id));
        let Some((t, n)) = at(laid, p - o) else { return };
        if let Some(s) = sel.as_mut().filter(|_| shift) {
            s.to = n..n;
            return;
        }
        let taps = sel.as_ref().map(|s| s.press).filter(|(t, q, _)| time - t < 0.4 && q.distance(p) < 5.0).map_or(1, |t| t.2 % 3 + 1);
        let by = [By::Letter, By::Word, By::Paragraph][taps as usize - 1];
        let r = grown(t, n, by);
        *sel = Some(Sel { from: r.clone(), to: r, by, press: (time, p, taps) });
        return;
    }
    let Some(s) = sel.as_mut().filter(|_| down && resp.is_pointer_button_down_on() && resp.dragged_by(PointerButton::Primary)) else { return };
    if let Some((t, n)) = at(laid, p - o) {
        s.to = grown(t, n, s.by);
    }
    // further than what's in view: it follows
    let clip = ui.clip_rect();
    let over = (clip.top() + 8.0 - p.y).max(0.0) - (p.y - clip.bottom() + 8.0).max(0.0);
    if over != 0.0 {
        ui.scroll_with_delta(egui::vec2(0.0, (over * 0.5).clamp(-40.0, 40.0)));
        ui.ctx().request_repaint();
    }
}

/// Ctrl+C and Ctrl+A. Returns whether to copy.
pub fn keys(ui: &Ui, id: Id, laid: &Laid, sel: &mut Option<Sel>) -> bool {
    // (while something is being written these are for that)
    if ui.memory(|m| m.focused()).is_some_and(|f| ui.ctx().memory(|m| m.has_focus(f)) && ui.ctx().text_edit_focused()) {
        return false;
    }
    if ui.data(|d| d.get_temp::<Id>(active())) == Some(id) && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
        *sel = all(laid);
    }
    let some = sel.as_ref().is_some_and(|s| !s.range().is_empty());
    some && ui.input_mut(|i| {
        let n = i.events.len();
        i.events.retain(|e| !matches!(e, Event::Copy));
        i.events.len() < n
    })
}

pub fn copy(ctx: &egui::Context, laid: &Laid, sel: &Option<Sel>) {
    if let Some(s) = sel {
        let (plain, html) = text(laid, &s.range());
        crate::sys::copy_rich(ctx, &html, &plain);
    }
}

/// What's selected, as plain text and as HTML.
fn text(laid: &Laid, r: &Range<usize>) -> (String, String) {
    let (mut plain, mut html) = (String::new(), String::new());
    let mut before: Option<&TextLine> = None;
    for t in laid.lines() {
        let (a, b) = (r.start.max(t.start), r.end.min(t.end()));
        if a >= b && !(t.wide.is_empty() && r.contains(&t.start)) {
            continue;
        }
        if let Some(l) = before {
            if l.para == t.para {
                if l.hard {
                    plain.push('\n');
                    html.push_str("<br>");
                } else if l.tail > 0 {
                    plain.push(' ');
                    html.push(' ');
                }
            } else if t.rect.top() < l.rect.bottom() - 2.0 && t.rect.left() != l.rect.left() {
                // the next column of a table
                plain.push('\t');
                html.push_str(" &nbsp; ");
            } else {
                let far = t.rect.top() - l.rect.bottom() > l.rect.height() * 0.6;
                plain.push_str(if far { "\n\n" } else { "\n" });
                html.push_str(if far { "<br><br>" } else { "<br>" });
            }
        }
        before = Some(t);
        if a >= b {
            continue;
        }
        let (a, b) = (a - t.start, b - t.start);
        let bytes = |n: usize| t.text.char_indices().nth(n).map_or(t.text.len(), |c| c.0);
        let said = |a: usize, b: usize| t.text[bytes(a)..bytes(b)].chars().filter(|c| !crate::lines::unseen(*c)).collect::<String>();
        plain.push_str(&said(a, b));
        // in the order it's read
        let mut spans: Vec<&Span> = t.spans.iter().collect();
        spans.sort_by_key(|s| s.letters.start);
        for s in spans {
            let (a, b) = (a.max(s.letters.start), b.min(s.letters.end));
            if a < b {
                html.push_str(&dressed(&said(a, b), &s.look, s.link.map(|l| laid.link(l))));
            }
        }
    }
    let html = if crate::bidi::starts_rtl(&plain) { format!("<div dir=\"rtl\">{html}</div>") } else { format!("<div>{html}</div>") };
    (plain, html)
}

/// Text with its looks written on it.
fn dressed(s: &str, f: &Fmt, link: Option<&str>) -> String {
    if s.is_empty() {
        return String::new();
    }
    let none = Fmt::default();
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let mut css = String::new();
    if f.size != none.size && f.size >= 1.0 {
        css += &format!("font-size:{}px;", (f.size * 10.0).round() / 10.0);
    }
    if let Some(n) = f.family.filter(|_| f.family != none.family).and_then(crate::fonts::name) {
        css += &format!("font-family:'{n}';");
    }
    if let Some(c) = f.color.filter(|c| c.a() > 200 && link.is_none()) {
        css += &format!("color:{};", hex(c));
    }
    if let Some(c) = f.bg {
        css += &format!("background-color:{};", hex(c));
    }
    let mut out = crate::html::escape(s).replace('\u{a0}', "&nbsp;");
    for (on, tag) in [(f.weight >= 600, "b"), (f.italic, "i"), (f.underline && link.is_none(), "u"), (f.strike, "s")] {
        if on {
            out = format!("<{tag}>{out}</{tag}>");
        }
    }
    if !css.is_empty() {
        out = format!("<span style=\"{css}\">{out}</span>");
    }
    if let Some(l) = link {
        out = format!("<a href=\"{}\">{out}</a>", crate::html::escape(l));
    }
    out
}
