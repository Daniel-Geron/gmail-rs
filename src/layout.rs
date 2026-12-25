//! A mail's body. The blocks from `render` are laid out once for a given width (see `place`),
//! which gives a flat list of things to paint; drawing a frame is then only a matter of painting
//! the ones in view. Also links, and selecting text.

use crate::frames::Round;
use crate::css::{Gradient, Len, Size};
use crate::images::Images;
use crate::place::Lay;
use crate::render::{Block, Edge, Fit, Mark};
use crate::select::{Sel, TextLine};
use crate::widgets::Rows;
use egui::text::LayoutJob;
use egui::{Align, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// A message's body, ready to show.
#[derive(Default)]
pub struct Body {
    pub blocks: Vec<Block>,
    /// has pictures on a server
    pub remote: bool,
    /// what's quoted was brought out with "•••"
    pub(crate) out: bool,
    /// a sign-in or verification code that's in it
    pub(crate) code: Option<String>,
    /// picture sizes, kept when the picture itself is dropped from memory
    pub(crate) sizes: HashMap<String, Vec2>,
    pub(crate) laid: Option<(u64, Laid)>,
    /// the text that's selected
    pub(crate) sel: Option<Sel>,
    /// the last pass it was drawn in
    pass: u64,
}

impl Body {
    pub fn new(blocks: Vec<Block>, remote: bool) -> Body {
        Body { blocks, remote, ..Default::default() }
    }
}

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

/// What a text stands on: a color, if the mail gives one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ground {
    pub color: Option<Color32>,
    /// there's a picture as well, but it isn't there (yet)
    pub lost: bool,
    /// in something that's faded: what's seen through it, and how much of it there is to see
    pub far: Option<(Color32, f32)>,
}

pub(crate) struct Laid {
    size: Vec2,
    pub(crate) items: Vec<Item>,
    links: Vec<String>,
    /// where the links are, the one on top last
    spots: Vec<(Rect, usize)>,
    /// which items are lines of text
    lines: Vec<usize>,
}

impl Laid {
    pub(crate) fn new(size: Vec2, mut items: Vec<Item>, links: Vec<String>) -> Laid {
        // every letter gets its number, in the order they're read
        let mut n = 0;
        let mut whole: HashMap<usize, Range<usize>> = HashMap::new();
        for i in &mut items {
            let Item::Line(t) = i else { continue };
            if t.para > 0 {
                t.start = n;
                n += t.wide.len();
                whole.entry(t.para).or_insert(t.start..n).end = n;
                n += t.tail + usize::from(t.hard);
            }
        }
        let mut l = Laid { size, items, links, spots: vec![], lines: vec![] };
        for (i, it) in l.items.iter_mut().enumerate() {
            match it {
                // (the number beside a list item isn't part of the text)
                Item::Line(t) if t.para > 0 => {
                    t.whole = whole[&t.para].clone();
                    l.lines.push(i);
                    l.spots.extend(t.spans.iter().filter_map(|s| Some((Rect::from_x_y_ranges(s.x.0..=s.x.1, t.rect.y_range()), s.link?))));
                }
                Item::Image { rect, link: Some(k), .. } | Item::Hit { rect, link: k } => l.spots.push((*rect, *k)),
                _ => {}
            }
        }
        l
    }

    pub(crate) fn lines(&self) -> impl DoubleEndedIterator<Item = &TextLine> + Clone {
        self.lines.iter().filter_map(|i| if let Item::Line(t) = &self.items[*i] { Some(&**t) } else { None })
    }

    pub(crate) fn link(&self, i: usize) -> &str {
        &self.links[i]
    }

    fn link_at(&self, p: Pos2) -> Option<usize> {
        self.spots.iter().rev().find(|(r, _)| r.expand2(vec2(1.0, 0.0)).contains(p)).map(|s| s.1)
    }
}

/// A picture or a gradient behind a box.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub what: LayerOf,
    pub size: Size,
    pub pos: [Len; 2],
    pub repeat: [bool; 2],
}

#[derive(Clone, Debug)]
pub(crate) enum LayerOf {
    Picture(String),
    Gradient(Arc<Gradient>),
}

pub(crate) enum Item {
    /// a place kept for something that is known later (a background goes under its contents)
    Later,
    /// `edge`: how wide the frame around it is, which `back` begins inside of
    Fill { rect: Rect, color: Option<Color32>, back: Vec<Layer>, edge: [f32; 4], round: Round, fade: f32 },
    Border { rect: Rect, sides: [Edge; 4], round: Round },
    Line(Box<TextLine>),
    /// `alt`: words that stand in for a picture that isn't shown. `cut`: only what's in there is
    /// seen, and has the round corners
    Image { rect: Rect, round: Round, key: Option<String>, alt: Option<Box<LayoutJob>>, link: Option<usize>, fit: Fit, fade: f32, cut: Option<Rect> },
    Mark { rect: Rect, kind: Mark, color: Color32 },
    Hit { rect: Rect, link: usize },
    Quote { rect: Rect },
    /// what follows is only seen in here, up to the `Unclip` that belongs to it
    Clip(Rect),
    Unclip,
}

pub(crate) fn luminance(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

#[cfg(test)]
impl<'a> View<'a> {
    /// Black on white, with pictures from everywhere (which tests have made themselves).
    pub fn plain(images: &'a mut Images) -> View<'a> {
        View { images, show_images: true, dark: false, text: Color32::from_gray(0x22), link: crate::render::LINK, page_bg: Color32::WHITE, cid: &|_| None, clicked: None, hovered: None, salt: egui::Id::new("body") }
    }
}

impl View<'_> {
    /// The text color to use: the mail's own, unless it would be hard to read on our
    /// background (dark theme without a background of the mail's own).
    pub(crate) fn color(&self, c: Option<Color32>, on: Ground, link: bool) -> Color32 {
        let under = on.color.unwrap_or(self.page_bg);
        let Some(c) = c else {
            if on.color.is_some() {
                return if luminance(under) > 0.55 { Color32::from_gray(0x22) } else { Color32::from_gray(0xee) };
            }
            return if link { self.link } else { self.text };
        };
        if on.color.is_none() && link && c == crate::render::LINK {
            return self.link;
        }
        // (elsewhere the mail knows best: some text isn't meant to be seen)
        if (on.color.is_none() && self.dark || on.lost) && c.a() > 0 && (luminance(c) - luminance(under)).abs() < 0.3 {
            // flip lightness, keep hue roughly
            let mix = |v: u8| if luminance(under) < 0.5 { v as f32 + (255.0 - v as f32) * 0.75 } else { v as f32 * 0.35 } as u8;
            return Color32::from_rgb(mix(c.r()), mix(c.g()), mix(c.b()));
        }
        c
    }

    /// A color in something that's faded as a whole. If it was only see-through, what's under it
    /// in there would show: it's mixed with what's behind all of that instead. `on`: what the box
    /// (or the text) stands on.
    pub(crate) fn faint(&self, c: Color32, fade: f32, on: Ground) -> Color32 {
        if fade >= 1.0 || fade <= 0.0 {
            return c.gamma_multiply(fade.clamp(0.0, 1.0));
        }
        let Some((back, _)) = self.fading(on, fade).far else { return c.gamma_multiply(fade) };
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        let mix = |x: u8, y: u8| (x as f32 * fade + y as f32 * (1.0 - fade)).round() as u8;
        Color32::from_rgba_unmultiplied(mix(r, back.r()), mix(g, back.g()), mix(b, back.b()), a)
    }

    /// The same ground in a box that's faded so much (with everything it's in).
    pub(crate) fn fading(&self, on: Ground, fade: f32) -> Ground {
        let near = on.color.unwrap_or(self.page_bg);
        let (far, before) = on.far.unwrap_or((near, 1.0));
        if fade <= 0.0 || fade > before - 0.001 || on.lost && on.far.is_none() {
            return on;
        }
        // what's right behind it is faded as well then
        let mix = |far: u8, near: u8| ((far as f32 * (1.0 - before) + near as f32 * (before - fade)) / (1.0 - fade)).round() as u8;
        Ground { far: Some((Color32::from_rgb(mix(far.r(), near.r()), mix(far.g(), near.g()), mix(far.b(), near.b())), fade)), ..on }
    }

    /// The image key of a picture's address. None: it isn't to be shown.
    pub(crate) fn key(&self, src: &str) -> Option<String> {
        if let Some(cid) = src.strip_prefix("cid:") {
            (self.cid)(cid)
        } else if src.starts_with("http") {
            self.show_images.then(|| src.to_string())
        } else {
            src.starts_with("data:").then(|| src.to_string())
        }
    }

    /// Draws the body at the cursor, as wide as the space there is.
    pub fn show(&mut self, ui: &mut Ui, body: &mut Body) {
        let w = ui.available_width().max(40.0);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (w.to_bits(), ui.ctx().pixels_per_point().to_bits(), self.dark, self.show_images, self.images.loaded, body.out).hash(&mut h);
            (self.text, self.link, self.page_bg, crate::fonts::atlas(ui.ctx())).hash(&mut h);
            h.finish()
        };
        if body.laid.as_ref().is_none_or(|(k, _)| *k != key) {
            let laid = Lay::run(ui.painter().clone(), self, &body.blocks, body.out, &mut body.sizes, w);
            body.laid = Some((key, laid));
        }
        // a message that comes back has nothing selected
        let pass = ui.ctx().cumulative_pass_nr();
        if body.pass + 2 < pass {
            body.sel = None;
        }
        body.pass = pass;
        // what can't be made as narrow as the window goes sideways
        if body.laid.as_ref().is_some_and(|l| l.1.size.x > w + 0.5) {
            egui::ScrollArea::horizontal().id_salt(self.salt.with("wide")).auto_shrink([false, true]).show(ui, |ui| self.inside(ui, body));
        } else {
            self.inside(ui, body);
        }
    }

    fn inside(&mut self, ui: &mut Ui, body: &mut Body) {
        let Body { laid: Some((_, laid)), sel, out, .. } = body else { return };
        let (all, _) = ui.allocate_exact_size(laid.size, Sense::hover());
        let o = all.min.round().to_vec2();
        self.point(ui, laid, all, o, sel);
        if self.paint(ui, laid, o, *out, sel.as_ref()) {
            *out = !*out;
            // (the letters after it get other numbers)
            *sel = None;
            ui.ctx().request_repaint();
        }
    }

    /// The mouse and the keyboard: links, their menu, selecting and copying.
    fn point(&mut self, ui: &mut Ui, laid: &Laid, all: Rect, o: Vec2, sel: &mut Option<Sel>) {
        let resp = ui.interact(all, self.salt, Sense::click_and_drag());
        let over = resp.hover_pos().map(|p| p - o).filter(|_| ui.clip_rect().contains(resp.hover_pos().unwrap_or_default()));
        let on = over.and_then(|p| laid.link_at(p));
        if let Some(l) = on {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            self.hovered = Some(laid.links[l].clone());
            if resp.clicked() || resp.middle_clicked() {
                self.clicked = Some(laid.links[l].clone());
            }
        } else if over.is_some_and(|p| laid.lines().any(|t| t.rect.contains(p))) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        crate::select::mouse(ui, &resp, laid, o, sel);
        let copy = crate::select::keys(ui, self.salt, laid, sel);
        // the menu stays on the link that was right-clicked, wherever the pointer goes next
        let kept = resp.id.with("menu_link");
        if resp.secondary_clicked() {
            ui.ctx().data_mut(|d| match on {
                Some(l) => _ = d.insert_temp(kept, laid.links[l].clone()),
                None => d.remove::<String>(kept),
            });
        }
        let link = ui.ctx().data(|d| d.get_temp::<String>(kept));
        let some = sel.as_ref().is_some_and(|s| !s.range().is_empty());
        let mut chosen = copy;
        resp.context_menu(|ui| {
            crate::theme::menu_pad(ui);
            ui.set_min_width(190.0);
            if let Some(link) = &link {
                let mail = link.strip_prefix("mailto:").map(|m| m.split('?').next().unwrap_or(m).to_string());
                if ui.menu_btn(if mail.is_some() { "Write to this address" } else { "Open link" }) {
                    self.clicked = Some(link.clone());
                }
                if ui.menu_btn(if mail.is_some() { "Copy email address" } else { "Copy link address" }) {
                    ui.ctx().copy_text(mail.clone().unwrap_or_else(|| link.clone()));
                }
                if some {
                    crate::widgets::menu_line(ui);
                }
            }
            if some || link.is_none() {
                chosen |= ui.menu_keys(some, "Copy", "Ctrl+C");
            }
            if link.is_none() && ui.menu_keys(true, "Select all", "Ctrl+A") {
                *sel = crate::select::all(laid);
            }
        });
        if chosen {
            crate::select::copy(ui.ctx(), laid, sel);
        }
        // with the keyboard: Tab goes from link to link, Enter opens one
        let clip = ui.clip_rect();
        let mut last = None;
        for (r, l) in &laid.spots {
            let r = r.translate(o);
            if last.replace(*l) == Some(*l) || !r.intersects(clip) {
                continue;
            }
            let k = ui.interact(r, self.salt.with(("link", l)), Sense::focusable_noninteractive());
            crate::widgets::ring(ui, &k, 2);
            if k.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                self.clicked = Some(laid.links[*l].clone());
            }
        }
    }

    /// Returns whether the "•••" was clicked.
    fn paint(&mut self, ui: &mut Ui, laid: &Laid, o: Vec2, out: bool, sel: Option<&Sel>) -> bool {
        let mut toggled = false;
        let whole = ui.clip_rect();
        // (the way back out of boxes that cut off what's too big for them)
        let mut clips = vec![];
        let chosen = sel.map(|s| s.range()).filter(|r| !r.is_empty());
        for it in &laid.items {
            let seen = |r: &Rect| r.translate(o).intersects(ui.clip_rect());
            match it {
                Item::Clip(r) => {
                    clips.push(ui.clip_rect());
                    ui.set_clip_rect(ui.clip_rect().intersect(r.translate(o).round()));
                }
                Item::Unclip => {
                    if let Some(c) = clips.pop() {
                        ui.set_clip_rect(c);
                    }
                }
                Item::Fill { rect, color, back, edge, round, fade } if seen(rect) => {
                    let r = rect.translate(o).round();
                    if let Some(c) = color {
                        crate::frames::filled(ui.painter(), r, *round, *c, None);
                    }
                    for l in back.iter().rev() {
                        self.layer(ui, r, edge, l, *round, *fade);
                    }
                }
                Item::Border { rect, sides, round } if seen(rect) => crate::frames::borders(ui.painter(), rect.translate(o).round(), sides, *round),
                Item::Line(t) if seen(&t.rect.expand(t.rect.height())) => {
                    for (r, c) in &t.under {
                        crate::frames::sharp(ui.painter(), r.translate(o).round(), *c);
                    }
                    for (pos, job) in &t.jobs {
                        let g = ui.painter().layout_job(job.clone());
                        ui.painter().galley((*pos + o).round(), g, self.text);
                    }
                    for (r, c) in &t.over {
                        let at = (r.min + o).round();
                        crate::frames::sharp(ui.painter(), Rect::from_min_size(at, vec2((r.max.x + o.x).round() - at.x, r.height())), *c);
                    }
                    if let Some(s) = &chosen {
                        for r in t.marks(s) {
                            ui.painter().rect_filled(r.translate(o).round(), 0.0, crate::select::COLOR);
                        }
                    }
                }
                Item::Image { rect, round, key, alt, fit, fade, cut, .. } if seen(rect) => {
                    let r = rect.translate(o);
                    match key.as_deref().and_then(|k| self.images.get(k)) {
                        Some((t, own)) => {
                            key.iter().for_each(|k| self.images.play(k));
                            let (mut r, mut uv) = (r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)));
                            let k = r.size() / own.max(vec2(1.0, 1.0));
                            match fit {
                                Fit::Fill => {}
                                Fit::Contain => r = Rect::from_center_size(r.center(), own * k.min_elem()),
                                Fit::Cover => uv = Rect::from_center_size(uv.center(), k / k.max_elem()),
                            }
                            if let Some(c) = cut {
                                let part = r.intersect(c.translate(o));
                                if !part.is_positive() {
                                    continue;
                                }
                                let of = |p: Pos2| uv.min + (p - r.min) / r.size() * uv.size();
                                (r, uv) = (part, Rect::from_min_max(of(part.min), of(part.max)));
                            }
                            crate::frames::filled(ui.painter(), r, *round, Color32::WHITE.gamma_multiply(*fade), Some((t.id(), uv)));
                        }
                        None => {
                            if let Some(job) = alt.as_ref().filter(|_| key.as_deref().is_none_or(|k| self.images.lost(k))) {
                                let g = ui.painter().layout_job((**job).clone());
                                let x = match job.halign {
                                    Align::Max => r.right(),
                                    _ => r.left(),
                                };
                                ui.painter().with_clip_rect(ui.clip_rect().intersect(r.expand(1.0))).galley(pos2(x, r.top()).round(), g, self.text);
                            }
                        }
                    }
                }
                Item::Mark { rect, kind, color } if seen(rect) => {
                    let r = rect.translate(o);
                    match kind {
                        Mark::Disc => _ = ui.painter().circle_filled(r.center(), r.width() / 2.0, *color),
                        Mark::Circle => _ = ui.painter().circle_stroke(r.center(), r.width() / 2.0 - 0.5, Stroke::new(1.0, *color)),
                        _ => crate::frames::sharp(ui.painter(), r.round(), *color),
                    }
                }
                Item::Quote { rect } if seen(rect) => {
                    let resp = ui.interact(rect.translate(o).round(), self.salt.with("quote"), Sense::click());
                    toggled |= crate::widgets::dots(ui, resp, out, self.page_bg, self.text);
                }
                _ => {}
            }
        }
        ui.set_clip_rect(whole);
        toggled
    }

    /// A picture behind a box, as often as it takes to fill it. The first one goes inside the
    /// frame, whose sides are as wide as `edge` says; the others go on under it.
    fn layer(&mut self, ui: &Ui, r: Rect, edge: &[f32; 4], l: &Layer, round: Round, fade: f32) {
        let home = Rect::from_min_max(r.min + vec2(edge[3], edge[0]), r.max - vec2(edge[1], edge[2]));
        // (a gradient has no size of its own: it's as big as the box)
        let own = match &l.what {
            LayerOf::Picture(k) => match self.images.get(k) {
                Some((_, s)) => {
                    self.images.play(k);
                    s.max(vec2(1.0, 1.0))
                }
                None => return,
            },
            LayerOf::Gradient(_) => home.size(),
        };
        let size = match l.size {
            Size::Cover => own * (home.size() / own).max_elem(),
            Size::Contain => own * (home.size() / own).min_elem(),
            Size::Of(w, h) => {
                let grows = matches!(l.what, LayerOf::Picture(_));
                match (w.map(|w| w.of(home.width())), h.map(|h| h.of(home.height()))) {
                    (Some(w), Some(h)) => vec2(w, h),
                    (Some(w), None) => vec2(w, if grows { w * own.y / own.x } else { own.y }),
                    (None, Some(h)) => vec2(if grows { h * own.x / own.y } else { own.x }, h),
                    (None, None) => own,
                }
            }
        };
        if !(size.x >= 0.5 && size.y >= 0.5) {
            return;
        }
        let tex = match &l.what {
            LayerOf::Picture(k) => self.images.get(k).map(|t| t.0.id()),
            LayerOf::Gradient(g) => {
                let s = size.round();
                Some(self.images.made(&format!("{}x{} {}", s.x, s.y, g.name), || g.draw(s)).id())
            }
        };
        let Some(tex) = tex else { return };
        // where the first one goes, and the others from there
        let spots = |home: egui::Rangef, all: egui::Rangef, one: f32, at: Len, repeat: bool| -> Vec<f32> {
            let first = home.min
                + match at {
                    Len::Px(p) => p,
                    Len::Pct(p) => (home.span() - one) * p / 100.0,
                    Len::Sum(a, p) => a + (home.span() - one) * p / 100.0,
                };
            if !repeat {
                return vec![first];
            }
            let first = first - ((first - all.min) / one).ceil() * one;
            let n = ((all.max - first) / one).ceil().clamp(1.0, 400.0) as usize;
            (0..n).map(|i| first + i as f32 * one).collect()
        };
        for y in spots(home.y_range(), r.y_range(), size.y, l.pos[1], l.repeat[1]) {
            for x in spots(home.x_range(), r.x_range(), size.x, l.pos[0], l.repeat[0]) {
                let tile = Rect::from_min_size(pos2(x, y), size);
                let part = tile.intersect(r);
                if !part.is_positive() || !part.intersects(ui.clip_rect()) {
                    continue;
                }
                let uv = Rect::from_min_max(((part.min - tile.min) / size).to_pos2(), ((part.max - tile.min) / size).to_pos2());
                // the box's round corners are only where this reaches them
                let (a, b) = (points(part), points(r));
                let own = Round([0, 1, 2, 3].map(|i| if a[i].distance(b[i]) < 0.6 { round.0[i] } else { Vec2::ZERO }));
                crate::frames::filled(ui.painter(), part, own, Color32::WHITE.gamma_multiply(fade), Some((tex, uv)));
            }
        }
    }
}

impl Item {
    pub(crate) fn shift(&mut self, d: Vec2) {
        match self {
            Item::Later | Item::Unclip => {}
            Item::Line(t) => t.shift(d),
            Item::Image { rect, cut, .. } => (*rect, *cut) = (rect.translate(d), cut.map(|c| c.translate(d))),
            Item::Fill { rect, .. } | Item::Border { rect, .. } | Item::Mark { rect, .. } | Item::Hit { rect, .. } | Item::Quote { rect } | Item::Clip(rect) => *rect = rect.translate(d),
        }
    }

    /// What there is to see of it.
    pub(crate) fn rect(&self) -> Option<Rect> {
        match self {
            Item::Fill { rect, .. } | Item::Border { rect, .. } | Item::Image { rect, .. } | Item::Mark { rect, .. } => Some(*rect),
            Item::Line(t) => Some(t.rect),
            _ => None,
        }
    }
}

/// The corners of a box, from the top left around with the clock.
pub(crate) fn points(r: Rect) -> [Pos2; 4] {
    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
}
