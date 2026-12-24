//! Places and draws a mail body. The blocks from `render` are laid out once for a given width
//! the way a browser does it (column widths from what is in them, margins that collapse,
//! floats, right-to-left tables), giving a flat list of things to paint. Drawing a frame is
//! then only a matter of painting the ones in view.

use crate::bidi::Tip;
use crate::images::Images;
use crate::render::{Block, BoxStyle, Flow, Fmt, Img, Inline, Len, Side, Table, VAlign};
use egui::text::LayoutJob;
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Rect, Sense, Stroke, TextFormat, Ui, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A message's body, ready to show.
#[derive(Default)]
pub struct Body {
    pub blocks: Vec<Block>,
    /// has pictures on a server
    pub remote: bool,
    /// quotes unfolded with "•••"
    open: HashSet<usize>,
    /// picture sizes, kept when the picture itself is dropped from memory
    sizes: HashMap<String, Vec2>,
    laid: Option<(u64, Laid)>,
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

struct Laid {
    size: Vec2,
    items: Vec<Item>,
    links: Vec<String>,
}

enum Item {
    /// a place kept for something that is known later (a background goes under its contents)
    Later,
    Fill { rect: Rect, color: Color32, radius: CornerRadius },
    Border { rect: Rect, sides: [(f32, Color32); 4], radius: CornerRadius },
    Text { pos: egui::Pos2, rect: Rect, job: LayoutJob, links: Vec<(Rect, usize)>, select: bool },
    Image { rect: Rect, radius: CornerRadius, key: Option<String>, alt: String, link: Option<usize> },
    Hit { rect: Rect, link: usize },
    Quote { rect: Rect, id: usize },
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
        if diff < 0.3 && (bg.is_none() || diff < 0.12) {
            // flip lightness, keep hue roughly
            let mix = |v: u8| if luminance(under) < 0.5 { v as f32 + (255.0 - v as f32) * 0.75 } else { v as f32 * 0.35 } as u8;
            return Color32::from_rgb(mix(c.r()), mix(c.g()), mix(c.b()));
        }
        c
    }

    fn format(&self, f: &Fmt, bg: Option<Color32>, link: Option<usize>) -> TextFormat {
        let family = match (f.mono, f.family, f.bold) {
            (true, ..) => FontFamily::Monospace,
            (_, Some(i), b) => {
                let name = crate::theme::MAIL_FONTS[i as usize].0;
                FontFamily::Name(if b { format!("{name} bold").into() } else { name.into() })
            }
            (_, None, true) => FontFamily::Name("bold".into()),
            _ => FontFamily::Proportional,
        };
        let mut tf = TextFormat::simple(FontId::new(f.size.max(1.0), family), self.color(f.color, f.bg.or(bg), link.is_some()));
        tf.italics = f.italic;
        tf.extra_letter_spacing = f.spacing;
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
        } else {
            tf.line_height = Some(f.lh.max(1.0));
        }
        // which link this is, so it can be found again after Hebrew lines are reordered
        // (only the background uses this number, and the difference is far below a pixel)
        tf.expand_bg = link.map_or(0.0, |l| (l + 1) as f32 * LINK_STEP);
        tf
    }

    /// Draws the body at the cursor, as wide as the space there is.
    pub fn show(&mut self, ui: &mut Ui, body: &mut Body) {
        let w = ui.available_width().max(40.0);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            let mut open: Vec<_> = body.open.iter().collect();
            open.sort();
            (w.to_bits(), ui.ctx().pixels_per_point().to_bits(), self.dark, self.show_images, self.images.loaded, open).hash(&mut h);
            (self.text, self.link, self.page_bg).hash(&mut h);
            h.finish()
        };
        if body.laid.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut l = Lay { p: ui.painter().clone(), v: self, open: &body.open, sizes: &mut body.sizes, items: vec![], links: vec![], floats: vec![], memo: HashMap::new(), cols: HashMap::new(), words: HashMap::new() };
            let h = l.root(&body.blocks, w);
            // a table that can't get narrower sticks out
            let right = l.items.iter().map(|i| i.right()).fold(w, f32::max);
            let laid = Laid { size: vec2(right, h), items: l.items, links: l.links };
            body.laid = Some((key, laid));
        }
        let laid = &body.laid.as_ref().unwrap().1;
        let (all, _) = ui.allocate_exact_size(laid.size, Sense::hover());
        if let Some(id) = self.paint(ui, laid, all.min.round()) {
            if !body.open.remove(&id) {
                body.open.insert(id);
            }
            ui.ctx().request_repaint();
        }
    }

    /// Returns the quote whose "•••" was clicked.
    fn paint(&mut self, ui: &mut Ui, laid: &Laid, origin: egui::Pos2) -> Option<usize> {
        let o = origin.to_vec2();
        let clip = ui.clip_rect();
        let seen = |r: &Rect| r.translate(o).intersects(clip);
        let mut toggled = None;
        for (i, it) in laid.items.iter().enumerate() {
            match it {
                Item::Later => {}
                Item::Fill { rect, color, radius } if seen(rect) => {
                    ui.painter().rect_filled(rect.translate(o).round(), *radius, *color);
                }
                Item::Border { rect, sides, radius } if seen(rect) => borders(ui.painter(), rect.translate(o).round(), sides, *radius),
                Item::Text { pos, rect, job, links, select } if seen(rect) => {
                    let g = ui.fonts_mut(|f| f.layout_job(job.clone()));
                    let pos = (*pos + o).round();
                    let r = rect.translate(o);
                    if *select && !ui.style().interaction.selectable_labels || !*select && links.is_empty() {
                        ui.painter().galley(pos, g, self.text);
                        continue;
                    }
                    let resp = ui.interact(r, self.salt.with(i), if *select { Sense::click_and_drag() } else { Sense::click() });
                    if *select {
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                        }
                        egui::text_selection::LabelSelectionState::label_text_selection(ui, &resp, pos, g, self.text, Stroke::NONE);
                    } else {
                        ui.painter().galley(pos, g, self.text);
                    }
                    let mut on = false;
                    if let Some(p) = resp.hover_pos() {
                        if let Some((_, l)) = links.iter().find(|(r, _)| r.translate(o).expand(1.0).contains(p)) {
                            self.on_link(&resp, &laid.links[*l]);
                            on = true;
                        }
                    }
                    if resp.secondary_clicked() && !on {
                        resp.ctx.data_mut(|d| d.remove::<String>(resp.id.with("menu_link")));
                    }
                    self.link_menu(&resp);
                }
                Item::Image { rect, radius, key, alt, link } if seen(rect) => {
                    let r = rect.translate(o);
                    match key.as_deref().and_then(|k| self.images.get(k)) {
                        Some((t, _)) => egui::Image::new((t.id(), r.size())).corner_radius(*radius).paint_at(ui, r),
                        None if key.is_none() && !alt.is_empty() && r.height() >= 12.0 => {
                            let g = crate::bidi::truncated(ui.painter(), alt, FontId::proportional(12.0), Color32::GRAY, r.width());
                            let x = if g.job.halign == Align::RIGHT { r.right() } else { r.left() };
                            ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, Color32::GRAY);
                        }
                        None => {}
                    }
                    if let Some(l) = link {
                        let resp = ui.interact(r, self.salt.with(i), Sense::click());
                        self.on_link(&resp, &laid.links[*l]);
                        self.link_menu(&resp);
                    }
                }
                Item::Hit { rect, link } if seen(rect) => {
                    let resp = ui.interact(rect.translate(o), self.salt.with(i), Sense::click());
                    self.on_link(&resp, &laid.links[*link]);
                    self.link_menu(&resp);
                }
                Item::Quote { rect, id } if seen(rect) => {
                    let btn = egui::Button::new(egui::RichText::new("•••").size(11.0).color(self.text)).corner_radius(4.0).min_size(vec2(26.0, 12.0)).fill(if self.dark { Color32::from_gray(0x44) } else { Color32::from_gray(0xe8) });
                    let mut child = ui.new_child(egui::UiBuilder::new().id_salt((self.salt, "quote", id)).max_rect(rect.translate(o)));
                    if child.add(btn).tip("Show or hide the earlier conversation").clicked() {
                        toggled = Some(*id);
                    }
                }
                _ => {}
            }
        }
        toggled
    }

    fn on_link(&mut self, r: &egui::Response, l: &str) {
        if r.hovered() {
            r.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            self.hovered = Some(l.to_string());
        }
        if r.clicked() {
            self.clicked = Some(l.to_string());
        }
        // the menu stays on the link that was right-clicked, wherever the pointer goes next
        if r.secondary_clicked() {
            r.ctx.data_mut(|d| d.insert_temp(r.id.with("menu_link"), l.to_string()));
        }
    }

    /// Right-click on a link: open it, or copy where it goes.
    fn link_menu(&mut self, r: &egui::Response) {
        let Some(link) = r.ctx.data(|d| d.get_temp::<String>(r.id.with("menu_link"))) else { return };
        r.context_menu(|ui| {
            ui.set_min_width(190.0);
            let mail = link.strip_prefix("mailto:").map(|m| m.split('?').next().unwrap_or(m).to_string());
            if ui.button(if mail.is_some() { "Write to this address" } else { "Open link" }).clicked() {
                self.clicked = Some(link.clone());
            }
            if ui.button(if mail.is_some() { "Copy email address" } else { "Copy link address" }).clicked() {
                ui.ctx().copy_text(mail.clone().unwrap_or_else(|| link.clone()));
            }
        });
    }
}

const LINK_STEP: f32 = 1.0 / 65536.0;

impl Item {
    fn shift(&mut self, d: Vec2) {
        match self {
            Item::Later => {}
            Item::Text { pos, rect, links, .. } => {
                *pos += d;
                *rect = rect.translate(d);
                for (r, _) in links {
                    *r = r.translate(d);
                }
            }
            Item::Fill { rect, .. } | Item::Border { rect, .. } | Item::Image { rect, .. } | Item::Hit { rect, .. } | Item::Quote { rect, .. } => *rect = rect.translate(d),
        }
    }
    fn right(&self) -> f32 {
        match self {
            Item::Fill { rect, .. } | Item::Image { rect, .. } => rect.right(),
            _ => 0.0,
        }
    }
}

fn corners(radius: &[f32; 4], r: Rect) -> CornerRadius {
    let [nw, ne, se, sw] = radius.map(|v| v.min(r.height() / 2.0).min(r.width() / 2.0).round() as u8);
    CornerRadius { nw, ne, sw, se }
}

fn borders(p: &Painter, r: Rect, s: &[(f32, Color32); 4], radius: CornerRadius) {
    if s.iter().all(|x| *x == s[0]) {
        p.rect_stroke(r, radius, Stroke::new(s[0].0, s[0].1), egui::StrokeKind::Inside);
        return;
    }
    let side = |a: egui::Pos2, b: egui::Pos2, c: Color32| {
        p.rect_filled(Rect::from_min_max(a, b), 0.0, c);
    };
    let (a, b) = (r.min, r.max);
    if s[0].0 > 0.0 { side(a, pos2(b.x, a.y + s[0].0), s[0].1) }
    if s[1].0 > 0.0 { side(pos2(b.x - s[1].0, a.y), b, s[1].1) }
    if s[2].0 > 0.0 { side(pos2(a.x, b.y - s[2].0), b, s[2].1) }
    if s[3].0 > 0.0 { side(a, pos2(a.x + s[3].0, b.y), s[3].1) }
}

// ------------------------------------------------------------------ layout

struct Float {
    rect: Rect,
    side: Side,
}

/// What a table's columns ask for.
struct Cols {
    min: Vec<f32>,
    max: Vec<f32>,
    px: Vec<Option<f32>>,
    pct: Vec<Option<f32>>,
    /// per cell in reading order: (row, first column, columns, rows)
    at: Vec<(usize, usize, usize, usize)>,
}

struct Lay<'l, 'i> {
    p: Painter,
    v: &'l mut View<'i>,
    open: &'l HashSet<usize>,
    sizes: &'l mut HashMap<String, Vec2>,
    items: Vec<Item>,
    links: Vec<String>,
    floats: Vec<Float>,
    /// narrowest and widest useful width of a block, by its address (blocks don't move while
    /// they are being laid out)
    memo: HashMap<*const Block, (f32, f32)>,
    cols: HashMap<*const Table, std::rc::Rc<Cols>>,
    words: HashMap<(String, u32, Option<u8>, (bool, bool), u32), f32>,
}

/// Two margins that meet become one.
fn collapse(a: f32, b: f32) -> f32 {
    if a >= 0.0 && b >= 0.0 { a.max(b) } else if a < 0.0 && b < 0.0 { a.min(b) } else { a + b }
}

struct Atom {
    w: f32,
    /// width of the space before it
    space: f32,
    /// can't start a line: it belongs to the word before
    glued: bool,
    what: What,
}

enum What {
    Word(usize, Range<usize>),
    /// item, size, its baseline from the top, what was drawn for it
    Thing(usize, Vec2, f32, Range<usize>),
    Break,
}

impl Lay<'_, '_> {
    fn root(&mut self, blocks: &[Block], w: f32) -> f32 {
        let h = self.blocks(blocks, 0.0, 0.0, w, None, false, false);
        h.max(self.floats_end())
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

    /// Left and right edge of the room floats leave at height `y`, and where that changes.
    fn band(&self, y: f32, h: f32, x: f32, w: f32) -> (f32, f32, Option<f32>) {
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

    /// Top and bottom margin of a block, with those of its first and last child that
    /// collapse through it.
    fn margins(&self, b: &Block, w: f32) -> (f32, f32) {
        match b {
            Block::Box { st, kids } => {
                let (mut t, mut b) = (st.margin[0].of(w), st.margin[2].of(w));
                if !st.root && st.float.is_none() {
                    let mut flow = kids.iter().filter(|k| float_of(k).is_none());
                    if open_side(st, 0) {
                        if let Some(k) = flow.next() {
                            t = collapse(t, self.margins(k, w).0);
                        }
                    }
                    if open_side(st, 2) && st.height == 0.0 {
                        if let Some(k) = kids.iter().rev().find(|k| float_of(k).is_none()) {
                            b = collapse(b, self.margins(k, w).1);
                        }
                    }
                }
                (t.clamp(-60.0, 300.0), b.clamp(-60.0, 300.0))
            }
            Block::Table(t) => (t.st.margin[0].of(w).clamp(-60.0, 300.0), t.st.margin[2].of(w).clamp(-60.0, 300.0)),
            _ => (0.0, 0.0),
        }
    }

    /// Stacks blocks. `top`/`bottom`: the first/last margin was already counted outside.
    #[allow(clippy::too_many_arguments)]
    fn blocks(&mut self, kids: &[Block], x: f32, y: f32, w: f32, bg: Option<Color32>, top: bool, bottom: bool) -> f32 {
        let mut cy = y;
        let mut pending = 0.0;
        let mut first = true;
        for b in kids {
            if let Some(side) = float_of(b) {
                self.float(b, side, x, cy + pending, w, bg);
                continue;
            }
            let (mt, mb) = self.margins(b, w);
            let gap = if first && top { 0.0 } else { collapse(pending, mt) };
            let h = self.block(b, x, cy + gap, w, bg);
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

    fn block(&mut self, b: &Block, x: f32, y: f32, w: f32, bg: Option<Color32>) -> f32 {
        match b {
            Block::Space(h) => *h,
            Block::Rule => {
                let color = Color32::from_gray(if self.v.dark && bg.is_none() { 0x55 } else { 0xdd });
                self.items.push(Item::Fill { rect: Rect::from_min_size(pos2(x, y + 7.0), vec2(w, 1.0)), color, radius: CornerRadius::ZERO });
                15.0
            }
            Block::Flow(f) => self.flow(f, x, y, w, bg),
            Block::Quote { id, kids } => {
                self.items.push(Item::Quote { rect: Rect::from_min_size(pos2(x, y + 4.0), vec2(40.0, 24.0)), id: *id });
                if !self.open.contains(id) {
                    return 32.0;
                }
                38.0 + self.blocks(kids, x, y + 38.0, w, bg, false, false)
            }
            Block::Box { st, kids } => {
                let y2 = if st.clear { y.max(self.floats_end()) } else { y };
                y2 - y + self.boxed(st, kids, x, y2, w, bg, None).y
            }
            Block::Table(t) => {
                let mut y2 = if t.st.clear { y.max(self.floats_end()) } else { y };
                // a table goes beside floats if it fits there, else below them
                let (min, max) = self.measure(b);
                let need = t.st.width.map_or(max.min(w), |l| l.of(w)).clamp(min.min(w), w);
                loop {
                    let (l, r, next) = self.band(y2, 1.0, x, w);
                    match next {
                        Some(n) if r - l < need - 0.5 => y2 = n,
                        _ => return y2 - y + self.table(t, l, y2, r - l, None, bg).y,
                    }
                }
            }
        }
    }

    /// Width a box takes when nothing but its contents decides (floats, buttons).
    fn fit(&mut self, b: &Block, w: f32) -> f32 {
        let (min, max) = self.measure(b);
        max.min(w).max(min.min(w))
    }

    fn float(&mut self, b: &Block, side: Side, x: f32, y: f32, w: f32, bg: Option<Color32>) {
        let st = style_of(b).unwrap();
        let m = [0, 1, 2, 3].map(|i| st.margin[i].of(w));
        let own = match st.width {
            Some(l) => outer(st, l.of(w), w),
            None => self.fit(b, w - m[1] - m[3]),
        };
        let own = st.max_w.map_or(own, |l| own.min(outer(st, l.of(w), w))).min(w);
        let full = own + m[1] + m[3];
        let mut y = y.max(self.floats.iter().map(|f| f.rect.top()).fold(0.0, f32::max));
        if st.clear {
            y = y.max(self.floats_end());
        }
        let left = loop {
            let (l, r, next) = self.band(y, 1.0, x, w);
            match next {
                Some(n) if r - l + 0.6 < full => y = n,
                _ => break if side == Side::Left { l } else { r - full },
            }
        };
        let h = self.alone(b, left + m[3], y + m[0], own, w, bg).y;
        self.floats.push(Float { rect: Rect::from_min_size(pos2(left, y), vec2(full, h + m[0] + m[2])), side });
    }

    /// A box out of the normal flow, `own` wide; percentages are of `w`.
    fn alone(&mut self, b: &Block, x: f32, y: f32, own: f32, w: f32, bg: Option<Color32>) -> Vec2 {
        match b {
            Block::Box { st, kids } => self.boxed(st, kids, x, y, w, bg, Some(own)),
            Block::Table(t) => self.table(t, x, y, own, Some(w), bg),
            _ => vec2(0.0, 0.0),
        }
    }

    /// A box without its vertical margins. `own`: its width is known and `x` is its edge.
    #[allow(clippy::too_many_arguments)]
    fn boxed(&mut self, st: &BoxStyle, kids: &[Block], x: f32, y: f32, w: f32, bg: Option<Color32>, own: Option<f32>) -> Vec2 {
        let (ml, mr) = (st.margin[3].of(w), st.margin[1].of(w));
        let room = (w - ml - mr).max(1.0);
        let (bx, bw) = match own {
            Some(o) => (x, o),
            None => {
                let mut bw = st.width.map_or(room, |l| outer(st, l.of(w), w));
                if let Some(m) = st.max_w {
                    bw = bw.min(outer(st, m.of(w), w));
                }
                if let Some(m) = st.min_w {
                    bw = bw.max(outer(st, m.of(w), w));
                }
                // wider than the window: narrow it instead of scrolling sideways
                let bw = bw.min(room).max(0.0);
                (x + ml + place(st, room - bw), bw)
            }
        };
        let pad = [0, 1, 2, 3].map(|i| st.pad[i].of(w) + st.border[i].0);
        let under = st.bg.or(bg);
        let slot = self.items.len();
        self.items.push(Item::Later);
        let (ix, iw) = (bx + pad[3], (bw - pad[1] - pad[3]).max(1.0));
        let iy = y + pad[0];
        if let Some((text, fmt)) = &st.marker {
            let job = LayoutJob::single_section(text.clone(), self.v.format(fmt, under, None));
            let g = self.p.layout_job(job.clone());
            let gap = fmt.size * 0.5;
            let px = if st.rtl { ix + iw + gap } else { ix - gap - g.size().x };
            let rect = Rect::from_min_size(pos2(px, iy), g.size());
            self.items.push(Item::Text { pos: rect.min, rect, job, links: vec![], select: false });
        }
        let ih = if st.root || own.is_some() {
            self.own_floats(|s| s.blocks(kids, ix, iy, iw, under, false, false), iy)
        } else {
            self.blocks(kids, ix, iy, iw, under, open_side(st, 0), open_side(st, 2) && st.height == 0.0)
        };
        let mut h = ih + pad[0] + pad[2];
        if st.marker.is_some() && h < 1.0 {
            h = st.marker.as_ref().unwrap().1.lh;
        }
        let h = h.max(if st.border_box { st.height } else if st.height > 0.0 { st.height + pad[0] + pad[2] } else { 0.0 });
        let rect = Rect::from_min_size(pos2(bx, y), vec2(bw, h));
        self.decorate(st, rect, slot);
        if let Some(l) = &st.link {
            let link = self.link(l);
            self.items[slot..].iter().all(|i| !matches!(i, Item::Hit { .. })).then(|| self.items.push(Item::Hit { rect, link }));
        }
        vec2(bw, h)
    }

    fn decorate(&mut self, st: &BoxStyle, rect: Rect, slot: usize) {
        if let Some(color) = st.bg {
            self.items[slot] = Item::Fill { rect, color, radius: corners(&st.radius, rect) };
        }
        if st.border.iter().any(|b| b.0 > 0.0) {
            self.items.push(Item::Border { rect, sides: st.border, radius: corners(&st.radius, rect) });
        }
    }

    fn link(&mut self, l: &str) -> usize {
        if self.links.last().is_none_or(|x| x != l) {
            self.links.push(l.to_string());
        }
        self.links.len() - 1
    }

    // -------------------------------------------------------------- how wide things are

    /// Narrowest and widest useful outer width, margins included.
    fn measure(&mut self, b: &Block) -> (f32, f32) {
        if let Some(m) = self.memo.get(&(b as *const _)) {
            return *m;
        }
        let m = match b {
            Block::Space(_) => (0.0, 0.0),
            Block::Rule => (1.0, 1.0),
            Block::Quote { .. } => (40.0, 400.0),
            Block::Flow(f) => self.measure_flow(f),
            Block::Box { st, kids } => {
                let side = sides(st);
                let m = st.margin[1].px() + st.margin[3].px();
                let (mut min, mut max) = match st.width {
                    Some(Len::Px(p)) => (outer(st, p, 0.0), outer(st, p, 0.0)),
                    _ => {
                        let (a, b) = self.measure_all(kids);
                        (a + side, b + side)
                    }
                };
                if let Some(Len::Px(p)) = st.max_w {
                    let cap = outer(st, p, 0.0);
                    (min, max) = (min.min(cap), max.min(cap));
                }
                if let Some(Len::Px(p)) = st.min_w {
                    let least = outer(st, p, 0.0);
                    (min, max) = (min.max(least), max.max(least));
                }
                (min + m, max + m)
            }
            Block::Table(t) => {
                let (min, max) = self.measure_table(t);
                let m = t.st.margin[1].px() + t.st.margin[3].px();
                match t.st.width {
                    Some(Len::Px(p)) => (min.max(p) + m, min.max(p) + m),
                    _ => (min + m, max.max(min) + m),
                }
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

    fn measure_flow(&mut self, f: &Flow) -> (f32, f32) {
        let atoms = self.atoms(f, None, None);
        let (mut min, mut max, mut word, mut line) = (0.0f32, 0.0f32, 0.0, 0.0);
        for a in &atoms {
            if matches!(a.what, What::Break) {
                (word, line) = (0.0, 0.0);
                continue;
            }
            // a picture may shrink with its column
            let least = match &a.what {
                What::Thing(i, ..) => match &f.items[*i] {
                    Inline::Image(im) if matches!(im.max_w, Some(Len::Pct(_))) || matches!(im.w, Some(Len::Pct(_))) => a.w.min(24.0),
                    Inline::Object(b) => self.measure(b).0,
                    _ => a.w,
                },
                _ => a.w,
            };
            word = if a.glued { word + least } else { least };
            line += if line > 0.0 { a.space } else { 0.0 } + a.w;
            min = min.max(word);
            max = max.max(line);
        }
        // a hair more, so rounding never wraps the last word
        (min + 0.5, max + 1.0)
    }

    fn columns(&mut self, t: &Table) -> std::rc::Rc<Cols> {
        if let Some(c) = self.cols.get(&(t as *const _)) {
            return c.clone();
        }
        // which columns each cell covers
        let mut at = vec![];
        let mut taken: Vec<usize> = vec![]; // per column: rows still covered from above
        for (ri, r) in t.rows.iter().enumerate() {
            let mut ci = 0;
            let mut now: Vec<(usize, usize, usize)> = vec![];
            for c in &r.cells {
                while taken.get(ci).is_some_and(|n| *n > 0) {
                    ci += 1;
                }
                let rs = c.rowspan.min(t.rows.len() - ri);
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
                    *n = rs - 1;
                }
            }
        }
        // columns only a wide colspan mentions, at the end, don't exist
        let real = at.iter().filter(|a| a.2 == 1).map(|a| a.1 + 1).chain(at.iter().map(|a| a.1 + 1)).max().unwrap_or(1);
        for a in &mut at {
            a.2 = a.2.min(real - a.1);
        }
        let n = real;
        let mut c = Cols { min: vec![0.0; n], max: vec![0.0; n], px: vec![None; n], pct: vec![None; n], at };
        let cells: Vec<_> = t.rows.iter().flat_map(|r| &r.cells).collect();
        let mut wide = vec![];
        for (i, cell) in cells.iter().enumerate() {
            let side = sides(&cell.st);
            let (mut min, mut max) = self.measure_all(&cell.kids);
            (min, max) = (min + side, max + side);
            let mut px = None;
            let mut pct = None;
            match cell.st.width.or(cell.st.min_w) {
                Some(Len::Px(_)) if t.fixed => px = Some(outer(&cell.st, cell.st.width.or(cell.st.min_w).unwrap().px(), 0.0)),
                Some(Len::Px(p)) => {
                    let w = outer(&cell.st, p, 0.0).max(min);
                    px = Some(w);
                    max = w;
                }
                Some(Len::Pct(p)) => pct = Some(p),
                None => {}
            }
            if let Some(Len::Px(p)) = cell.st.max_w {
                max = max.min(outer(&cell.st, p, 0.0)).max(min);
            }
            let (_, ci, cs, _) = c.at[i];
            if cs > 1 {
                wide.push((i, min, max, px, pct));
                continue;
            }
            c.min[ci] = c.min[ci].max(min);
            c.max[ci] = c.max[ci].max(max).max(c.min[ci]);
            if px.is_some() {
                c.px[ci] = Some(c.px[ci].unwrap_or(0.0).max(px.unwrap()));
            }
            if let Some(p) = pct {
                c.pct[ci] = Some(c.pct[ci].unwrap_or(0.0).max(p));
            }
        }
        for i in 0..n {
            if c.px[i].is_some() {
                // a column's given width counts over what the other cells would like
                c.max[i] = c.px[i].unwrap().max(c.min[i]);
            }
        }
        wide.sort_by_key(|w| c.at[w.0].2);
        for (i, min, max, px, pct) in wide {
            let (_, ci, cs, _) = c.at[i];
            let r = ci..ci + cs;
            let gaps = t.spacing * (cs as f32 - 1.0);
            if let Some(p) = pct {
                let has: f32 = r.clone().filter_map(|k| c.pct[k]).sum();
                let free: Vec<usize> = r.clone().filter(|k| c.pct[*k].is_none() && c.px[*k].is_none()).collect();
                for k in &free {
                    c.pct[*k] = Some(((p - has) / free.len() as f32).max(0.0));
                }
            }
            let need = [(min - gaps, false), (px.unwrap_or(max) - gaps, true)];
            for (want, is_max) in need {
                let list = if is_max { &c.max } else { &c.min };
                let have: f32 = r.clone().map(|k| list[k]).sum();
                let extra = want - have;
                if extra <= 0.0 {
                    continue;
                }
                // to the columns without a width of their own, in proportion to their text
                let mut who: Vec<usize> = r.clone().filter(|k| c.px[*k].is_none() && c.pct[*k].is_none()).collect();
                if who.is_empty() {
                    who = r.clone().collect();
                }
                let total: f32 = who.iter().map(|k| c.max[*k]).sum();
                for k in &who {
                    let part = if total > 0.0 { extra * c.max[*k] / total } else { extra / who.len() as f32 };
                    if is_max { c.max[*k] += part } else { c.min[*k] += part }
                }
            }
            for k in r {
                c.max[k] = c.max[k].max(c.min[k]);
            }
        }
        let c = std::rc::Rc::new(c);
        self.cols.insert(t as *const _, c.clone());
        c
    }

    // -------------------------------------------------------------- tables

    /// Column widths for a table whose columns share `inner`.
    fn share(&self, t: &Table, c: &Cols, inner: f32) -> Vec<f32> {
        let n = c.min.len();
        let sum = |v: &[f32]| v.iter().sum::<f32>();
        if t.fixed && t.st.width.is_some() {
            // the first row decides
            let given: Vec<Option<f32>> = (0..n).map(|i| c.pct[i].map(|p| inner * p / 100.0).or(c.px[i])).collect();
            let used: f32 = given.iter().flatten().sum();
            let free = given.iter().filter(|g| g.is_none()).count();
            let each = if free > 0 { ((inner - used) / free as f32).max(0.0) } else { 0.0 };
            let w: Vec<f32> = given.iter().map(|g| g.unwrap_or(each)).collect();
            let s = sum(&w).max(1.0);
            return if free == 0 || s > inner { w.iter().map(|x| x * inner / s).collect() } else { w };
        }
        let min = &c.min;
        if sum(min) >= inner {
            // doesn't fit even so: everything narrower
            let k = inner / sum(min).max(1.0);
            return min.iter().map(|m| m * k).collect();
        }
        // ever more generous ways to share the room; the answer lies between two of them
        let mut left = 100.0;
        let pct: Vec<Option<f32>> = c.pct.iter().map(|p| p.map(|p| { let p = p.min(left); left -= p; p })).collect();
        let g1: Vec<f32> = (0..n).map(|i| pct[i].map_or(min[i], |p| min[i].max(inner * p / 100.0))).collect();
        let g2: Vec<f32> = (0..n).map(|i| if pct[i].is_none() && c.px[i].is_some() { c.max[i] } else { g1[i] }).collect();
        let g3: Vec<f32> = (0..n).map(|i| if pct[i].is_none() { c.max[i] } else { g1[i] }).collect();
        let steps = [min, &g1, &g2, &g3];
        for s in steps.windows(2) {
            let (a, b) = (sum(s[0]), sum(s[1]));
            if inner <= b && b > a {
                let k = (inner - a) / (b - a);
                return (0..n).map(|i| s[0][i] + (s[1][i] - s[0][i]) * k).collect();
            }
        }
        // room to spare: to the columns without a width, else those with one, else all
        let extra = inner - sum(&g3);
        let mut auto: Vec<usize> = (0..n).filter(|i| pct[*i].is_none() && c.px[*i].is_none()).collect();
        if auto.iter().any(|i| g3[*i] > 0.0) {
            auto.retain(|i| g3[*i] > 0.0); // empty columns only fill up when all are empty
        }
        let px: Vec<usize> = (0..n).filter(|i| pct[*i].is_none() && c.px[*i].is_some()).collect();
        let who = if !auto.is_empty() { auto } else if !px.is_empty() { px } else { (0..n).collect() };
        let total: f32 = who.iter().map(|i| g3[*i]).sum();
        let mut w = g3;
        for i in &who {
            w[*i] += if total > 0.0 { extra * w[*i] / total } else { extra / who.len() as f32 };
        }
        w
    }

    /// `full`: a float or a table in a line, `w` wide without its margins; percentages are of `full`.
    fn table(&mut self, t: &Table, x: f32, y: f32, w: f32, full: Option<f32>, bg: Option<Color32>) -> Vec2 {
        let st = &t.st;
        let alone = full.is_some();
        let full = full.unwrap_or(w);
        let (ml, mr) = if alone { (0.0, 0.0) } else { (st.margin[3].of(full), st.margin[1].of(full)) };
        let room = (w - ml - mr).max(1.0);
        let c = self.columns(t);
        let n = c.min.len();
        let side = sides(st);
        let gaps = t.spacing * (n as f32 + 1.0);
        let min = c.min.iter().sum::<f32>() + gaps + side;
        let natural = {
            // what it would take without a width of its own
            let (_, max) = self.measure_table(t);
            max.clamp(min.min(room), room.max(min.min(room)))
        };
        let mut tw = st.width.map_or(natural, |l| l.of(full));
        if let Some(m) = st.max_w {
            tw = tw.min(m.of(full));
        }
        if let Some(m) = st.min_w {
            tw = tw.max(m.of(full));
        }
        if !(t.fixed && st.width.is_some()) {
            tw = tw.max(min);
        }
        let tw = tw.min(room);
        let widths = self.share(t, &c, (tw - gaps - side).max(1.0));
        let tx = x + ml + place(st, room - tw);
        let pad = [0, 1, 2, 3].map(|i| st.pad[i].of(full) + st.border[i].0);
        let under = st.bg.or(bg);
        let slot = self.items.len();
        self.items.push(Item::Later);
        // the left edge of every column; right-to-left tables start at the right
        let mut edge = vec![0.0; n];
        let mut cx = if st.rtl { tx + tw - pad[1] - t.spacing } else { tx + pad[3] + t.spacing };
        for i in 0..n {
            if st.rtl {
                cx -= widths[i];
                edge[i] = cx;
                cx -= t.spacing;
            } else {
                edge[i] = cx;
                cx += widths[i] + t.spacing;
            }
        }
        struct Done<'c> {
            st: &'c BoxStyle,
            rect: Rect,
            h: f32,
            items: Range<usize>,
            row: usize,
            rows: usize,
            sides: [(f32, Color32); 4],
        }
        let mut done: Vec<Done> = vec![];
        let mut tops = vec![];
        let mut heights: Vec<f32> = vec![];
        let mut row_slots = vec![];
        let mut cy = y + pad[0] + t.spacing;
        let mut k = 0;
        for (ri, r) in t.rows.iter().enumerate() {
            tops.push(cy);
            row_slots.push(self.items.len());
            self.items.push(Item::Later);
            let mut h: f32 = r.height;
            for cell in &r.cells {
                let (_, ci, cs, rs) = c.at[k];
                k += 1;
                let cs = cs.max(1);
                let cw = widths[ci..ci + cs].iter().sum::<f32>() + t.spacing * (cs as f32 - 1.0);
                let left = if st.rtl { edge[ci + cs - 1] } else { edge[ci] };
                let mut sides = cell.st.border;
                if t.collapse {
                    // neighbors share one line
                    let first = if st.rtl { 1 } else { 3 };
                    if ci > 0 && sides[4 - first].0 > 0.0 {
                        sides[first].0 = 0.0;
                    }
                    if ri > 0 && sides[2].0 > 0.0 {
                        sides[0].0 = 0.0;
                    }
                }
                let p = [0, 1, 2, 3].map(|i| cell.st.pad[i].of(tw) + sides[i].0);
                let start = self.items.len();
                self.items.push(Item::Later);
                let below = cell.st.bg.or(r.bg).or(under);
                let (ix, iy, iw) = (left + p[3], cy + p[0], (cw - p[1] - p[3]).max(1.0));
                let ch = self.own_floats(|s| s.blocks(&cell.kids, ix, iy, iw, below, false, false), iy) + p[0] + p[2];
                let want = ch.max(if cell.st.border_box || cell.st.height == 0.0 { cell.st.height } else { cell.st.height + cell.st.pad[0].px() + cell.st.pad[2].px() });
                if rs <= 1 {
                    h = h.max(want);
                }
                done.push(Done { st: &cell.st, rect: Rect::from_min_size(pos2(left, cy), vec2(cw, want)), h: ch, items: start..self.items.len(), row: ri, rows: rs, sides });
            }
            heights.push(h);
            // cells over several rows make the last of them taller when needed
            for d in done.iter().filter(|d| d.rows > 1 && d.row + d.rows == ri + 1) {
                let have = cy + heights[ri] - tops[d.row];
                if d.rect.height() > have {
                    heights[ri] += d.rect.height() - have;
                }
            }
            cy += heights[ri] + t.spacing;
        }
        let mut th = cy + pad[2] - y;
        // a table taller than its rows shares the rest among them
        let more = (st.height - th).max(0.0) / heights.len().max(1) as f32;
        th += more * heights.len() as f32;
        let mut moved = vec![];
        for (i, h) in heights.iter_mut().enumerate() {
            moved.push(more * i as f32);
            tops[i] += more * i as f32;
            *h += more;
        }
        for (i, r) in t.rows.iter().enumerate() {
            if let Some(color) = r.bg {
                let (l, rt) = (tx + pad[3] + t.spacing, tx + tw - pad[1] - t.spacing);
                self.items[row_slots[i]] = Item::Fill { rect: Rect::from_min_max(pos2(l, tops[i]), pos2(rt, tops[i] + heights[i])), color, radius: CornerRadius::ZERO };
            }
        }
        for d in done {
            let last = d.row + d.rows - 1;
            let full = tops[last] + heights[last] - tops[d.row];
            let down = match d.st.valign {
                VAlign::Middle => (full - d.h) / 2.0,
                VAlign::Bottom => full - d.h,
                _ => 0.0,
            }
            .max(0.0);
            let by = vec2(0.0, (down + moved[d.row]).round());
            if by.y != 0.0 {
                for i in &mut self.items[d.items.clone()] {
                    i.shift(by);
                }
            }
            let rect = Rect::from_min_size(pos2(d.rect.left(), tops[d.row]), vec2(d.rect.width(), full));
            if let Some(color) = d.st.bg {
                self.items[d.items.start] = Item::Fill { rect, color, radius: corners(&d.st.radius, rect) };
            }
            if d.sides.iter().any(|b| b.0 > 0.0) {
                self.items.push(Item::Border { rect, sides: d.sides, radius: corners(&d.st.radius, rect) });
            }
        }
        self.decorate(st, Rect::from_min_size(pos2(tx, y), vec2(tw, th)), slot);
        vec2(tw, th)
    }

    /// `measure` for a table itself, without its margins.
    fn measure_table(&mut self, t: &Table) -> (f32, f32) {
        let c = self.columns(t);
        let extra = sides(&t.st) + t.spacing * (c.min.len() as f32 + 1.0);
        let sum = |v: &[f32]| v.iter().sum::<f32>();
        let (mut max, mut pct, mut rest) = (sum(&c.max), 0.0, 0.0);
        for i in 0..c.max.len() {
            match c.pct[i] {
                // a 30 % column 90 wide asks for a table 300 wide
                Some(p) if p > 0.0 => {
                    pct += p;
                    max = max.max(c.max[i] * 100.0 / p);
                }
                _ => rest += c.max[i],
            }
        }
        if pct > 0.0 && rest > 0.0 {
            max = max.max(rest * 100.0 / (100.0 - pct).max(1.0));
        }
        let min = sum(&c.min) + extra;
        (min, (max.min(4000.0) + extra).max(min))
    }

    // -------------------------------------------------------------- text

    fn word(&mut self, s: &str, f: &Fmt) -> f32 {
        let tf = self.v.format(f, None, None);
        let key = (s.to_string(), f.size.to_bits(), f.family, (f.bold, f.mono), f.spacing.to_bits());
        if let Some(w) = self.words.get(&key) {
            return *w;
        }
        let mut job = LayoutJob::single_section(s.to_string(), TextFormat { background: Color32::TRANSPARENT, ..tf });
        job.wrap.max_width = f32::INFINITY;
        let w = self.p.layout_job(job).size().x;
        self.words.insert(key, w);
        w
    }

    fn image_size(&mut self, im: &Img, avail: Option<f32>) -> (Vec2, Option<String>) {
        let key = if let Some(cid) = im.src.strip_prefix("cid:") {
            (self.v.cid)(cid)
        } else if im.src.starts_with("http") {
            self.v.show_images.then(|| im.src.clone())
        } else if im.src.starts_with("data:") {
            Some(im.src.clone())
        } else {
            None
        };
        let real = key.as_deref().and_then(|k| {
            if let Some((_, s)) = self.v.images.get(k) {
                self.sizes.insert(k.to_string(), s);
            }
            self.sizes.get(k).copied()
        });
        // percentages of nothing known yet: its own width
        let of = |l: Len| match (l, avail) {
            (Len::Px(p), _) => Some(p),
            (Len::Pct(p), Some(a)) => Some(a * p / 100.0),
            _ => None,
        };
        let ratio = real.map(|s| s.y / s.x.max(1.0));
        let mut s = match (im.w.and_then(of), im.h, real) {
            (Some(w), Some(h), _) => vec2(w, h),
            (Some(w), None, _) => vec2(w, ratio.map_or(0.0, |r| w * r)),
            (None, Some(h), Some(r)) => vec2(h * r.x / r.y.max(1.0), h),
            (None, None, Some(r)) => r,
            (None, h, None) => {
                let alt = if im.alt.is_empty() || key.is_some() { 0.0 } else { self.p.layout_no_wrap(im.alt.clone(), FontId::proportional(12.0), Color32::GRAY).size().x + 2.0 };
                vec2(alt, h.unwrap_or(if alt > 0.0 { 18.0 } else { 0.0 }))
            }
        };
        // narrower keeps the shape
        let mut shrink = |max: f32, now: f32| {
            if now > max && now > 0.0 {
                s *= max / now;
            }
        };
        let limit = im.max_w.and_then(of).into_iter().chain(avail).fold(f32::INFINITY, f32::min);
        let w = match (im.w.and_then(of), im.h, real) {
            (Some(w), ..) => w,
            (None, Some(h), Some(r)) => h * r.x / r.y.max(1.0),
            (None, _, Some(r)) => r.x,
            _ => 0.0,
        };
        shrink(limit, w);
        if let Some(m) = im.max_h {
            if s.y > m && s.y > 0.0 {
                s *= m / s.y;
            }
        }
        (s, key)
    }

    /// Cuts a paragraph into words and things. With a width, things are laid out (at 0,0).
    fn atoms(&mut self, f: &Flow, avail: Option<f32>, bg: Option<Color32>) -> Vec<Atom> {
        let mut out: Vec<Atom> = vec![];
        let mut space = 0.0;
        let mut fresh = true; // nothing before it on the line, or a space
        for (i, it) in f.items.iter().enumerate() {
            match it {
                Inline::Break => {
                    out.push(Atom { w: 0.0, space: 0.0, glued: false, what: What::Break });
                    (space, fresh) = (0.0, true);
                }
                Inline::Text { text, fmt, .. } => {
                    let sp = self.word(" ", fmt);
                    let mut at = 0;
                    for part in text.split_inclusive(' ') {
                        let word = part.trim_end_matches(' ');
                        if !word.is_empty() {
                            let w = self.word(word, fmt);
                            // "no wrap" text sticks to what comes before it
                            let glued = !fresh || fmt.nowrap && at > 0;
                            out.push(Atom { w: w + if glued && fresh { space } else { 0.0 }, space: if glued { 0.0 } else { space }, glued, what: What::Word(i, at - if glued && fresh && at > 0 { 1 } else { 0 }..at + word.len()) });
                            (space, fresh) = (0.0, false);
                        }
                        if word.len() < part.len() {
                            (space, fresh) = (sp, true);
                        }
                        at += part.len();
                    }
                }
                Inline::Image(im) => {
                    let (s, _) = self.image_size(im, avail);
                    out.push(Atom { w: s.x, space, glued: false, what: What::Thing(i, s, s.y, 0..0) });
                    // lines may break around pictures
                    (space, fresh) = (0.0, true);
                }
                Inline::Object(b) => {
                    let (s, base, items) = match avail {
                        None => (vec2(self.measure(b).1, 0.0), 0.0, 0..0),
                        Some(w) => {
                            let st = style_of(b).unwrap();
                            let m = [0, 1, 2, 3].map(|k| st.margin[k].of(w));
                            let own = st.width.map(|l| outer(st, l.of(w), w));
                            let own = own.unwrap_or_else(|| self.fit(b, w) - m[1] - m[3]);
                            let own = st.max_w.map_or(own, |l| own.min(outer(st, l.of(w), w)));
                            let own = st.min_w.map_or(own, |l| own.max(outer(st, l.of(w), w))).min(w).max(1.0);
                            let start = self.items.len();
                            let s = self.own_floats_size(|s| s.alone(b, m[3], m[0], own, w, bg));
                            let items = start..self.items.len();
                            let full = vec2(s.x + m[1] + m[3], s.y + m[0] + m[2]);
                            // it stands on the line with its last line of text
                            let base = self.items[items.clone()].iter().rev().find_map(|i| match i {
                                Item::Text { rect, job, .. } => Some(rect.bottom() - job.sections.last().map_or(4.0, |s| s.format.line_height.unwrap_or(s.format.font_id.size * 1.3) / 2.0 - s.format.font_id.size * 0.35)),
                                _ => None,
                            });
                            (full, base.unwrap_or(full.y), items)
                        }
                    };
                    out.push(Atom { w: s.x, space, glued: false, what: What::Thing(i, s, base, items) });
                    (space, fresh) = (0.0, true);
                }
            }
        }
        out
    }

    fn own_floats_size(&mut self, f: impl FnOnce(&mut Self) -> Vec2) -> Vec2 {
        let outer = std::mem::take(&mut self.floats);
        let s = f(self);
        self.floats = outer;
        s
    }

    fn flow(&mut self, f: &Flow, x: f32, y: f32, w: f32, bg: Option<Color32>) -> f32 {
        // lines of an undeclared direction each have their own
        if f.rtl.is_none() && f.items.iter().any(|i| matches!(i, Inline::Break)) && f.items.iter().any(|i| matches!(i, Inline::Text { text, .. } if crate::bidi::has_rtl(text))) {
            let mut h = 0.0;
            for line in f.items.split(|i| matches!(i, Inline::Break)) {
                h += if line.is_empty() { f.strut.1 } else { self.flow(&Flow { items: line.to_vec(), ..f.clone() }, x, y + h, w, bg) };
            }
            return h;
        }
        let has_rtl = f.items.iter().any(|i| matches!(i, Inline::Text { text, .. } if crate::bidi::has_rtl(text)));
        let rtl = f.rtl.unwrap_or_else(|| has_rtl && crate::bidi::starts_rtl(&f.items.iter().filter_map(|i| if let Inline::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect::<String>()));
        let align = f.align.unwrap_or(if rtl { Align::Max } else { Align::Min });
        let words = f.items.iter().all(|i| matches!(i, Inline::Text { .. } | Inline::Break));
        let (some, all) = f.items.iter().filter_map(|i| if let Inline::Text { fmt, .. } = i { Some(fmt.nowrap) } else { None }).fold((false, true), |(s, a), n| (s || n, a && n));
        if words && (all || !some) && self.band(y, 1e6, x, w).2.is_none() {
            // only text and nothing in the way: one piece, which can be selected as a whole
            let mut job = LayoutJob::default();
            for it in &f.items {
                match it {
                    Inline::Text { text, fmt, link } => {
                        let l = link.as_ref().map(|l| self.link(l));
                        job.append(text, 0.0, self.v.format(fmt, bg, l));
                    }
                    _ => {
                        let last = job.sections.last().map(|s| s.format.clone()).unwrap_or_else(|| self.v.format(&Fmt { size: f.strut.0, lh: f.strut.1, ..Default::default() }, bg, None));
                        job.append("\n", 0.0, last);
                    }
                }
            }
            job.wrap.max_width = if all && some { f32::INFINITY } else { w };
            return self.put(job, rtl, has_rtl, align, x, y, w, true).y;
        }
        self.lines(f, rtl, align, x, y, w, bg)
    }

    /// Adds a piece of text. Returns its size.
    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, job: LayoutJob, rtl: bool, has_rtl: bool, align: Align, x: f32, y: f32, w: f32, select: bool) -> Vec2 {
        let mut job = job;
        job.halign = align;
        if has_rtl || rtl {
            job = crate::bidi::fix_job_dir(&self.p, job, Some(rtl));
            job.halign = align;
        }
        let g = self.p.layout_job(job.clone());
        let px = match align {
            Align::Min => x,
            Align::Center => x + w / 2.0,
            Align::Max => x + w,
        };
        let pos = pos2(px, y);
        let rect = g.rect.translate(pos.to_vec2());
        let links = link_rects(&g, pos.to_vec2());
        let size = g.size();
        self.items.push(Item::Text { pos, rect, job, links, select: select && !has_rtl && !rtl });
        size
    }

    /// Text mixed with pictures and boxes, or running beside floats: line by line.
    #[allow(clippy::too_many_arguments)]
    fn lines(&mut self, f: &Flow, rtl: bool, align: Align, x: f32, y: f32, w: f32, bg: Option<Color32>) -> f32 {
        let atoms = self.atoms(f, Some(w), bg);
        let half = |size: f32, lh: f32| (lh / 2.0 + size * 0.35, lh / 2.0 - size * 0.35);
        let mut cy = y;
        let mut i = 0;
        while i < atoms.len() {
            let (l, r, next) = self.band(cy, f.strut.1, x, w);
            let room = r - l;
            // as many as fit
            let mut j = i;
            let mut used = 0.0;
            let mut stop = false;
            while j < atoms.len() {
                if matches!(atoms[j].what, What::Break) {
                    stop = true;
                    break;
                }
                // a word and what is glued to it go together
                let mut k = j + 1;
                let mut ww = atoms[j].w;
                while k < atoms.len() && atoms[k].glued {
                    ww += atoms[k].w;
                    k += 1;
                }
                let sp = if j > i { atoms[j].space } else { 0.0 };
                if used + sp + ww > room + 0.6 && j > i {
                    break;
                }
                if j == i && ww > room + 0.6 {
                    if let Some(n) = next {
                        if room < w - 0.5 {
                            cy = n; // no room beside the float
                            used = -1.0;
                            break;
                        }
                    }
                }
                used += sp + ww;
                j = k;
            }
            if used < 0.0 {
                continue;
            }
            let line = &atoms[i..j];
            i = if stop { j + 1 } else { j };
            let (mut up, mut down) = half(f.strut.0, f.strut.1);
            if f.strut.0 == 0.0 {
                (up, down) = (0.0, 0.0);
            }
            let mut tall: f32 = 0.0;
            for a in line {
                match &a.what {
                    What::Word(k, _) => {
                        if let Inline::Text { fmt, .. } = &f.items[*k] {
                            let (u, d) = half(fmt.size, fmt.lh);
                            (up, down) = (up.max(u), down.max(d));
                        }
                    }
                    What::Thing(k, s, base, _) => match valign_of(&f.items[*k]) {
                        VAlign::Middle => (up, down) = (up.max(s.y / 2.0 + f.strut.0 * 0.25), down.max(s.y / 2.0 - f.strut.0 * 0.25)),
                        VAlign::Top | VAlign::Bottom => tall = tall.max(s.y),
                        VAlign::Baseline => (up, down) = (up.max(*base), down.max(s.y - base)),
                    },
                    What::Break => {}
                }
            }
            let h = (up + down).max(tall);
            let spare = room - used;
            let mut cx = l + match align {
                Align::Min => 0.0,
                Align::Center => spare / 2.0,
                Align::Max => spare,
            }
            .max(0.0);
            // runs of words are one piece each; in right-to-left text the pieces go the other way
            let mut runs: Vec<Range<usize>> = vec![];
            for k in 0..line.len() {
                let word = matches!(line[k].what, What::Word(..));
                match runs.last_mut() {
                    Some(r) if word && matches!(line[r.start].what, What::Word(..)) => r.end = k + 1,
                    _ => runs.push(k..k + 1),
                }
            }
            if rtl {
                runs.reverse();
            }
            for r in runs {
                let first = r.start == 0;
                let lead = if first { 0.0 } else { line[r.start].space };
                let width: f32 = line[r.clone()].iter().map(|a| a.w + a.space).sum::<f32>() - line[r.start].space;
                if !rtl {
                    cx += lead;
                }
                match &line[r.start].what {
                    What::Word(..) => {
                        let mut job = LayoutJob::default();
                        for (n, a) in line[r.clone()].iter().enumerate() {
                            let What::Word(k, range) = &a.what else { continue };
                            let Inline::Text { text, fmt, link } = &f.items[*k] else { continue };
                            let id = link.as_ref().map(|l| self.link(l));
                            let tf = self.v.format(fmt, bg, id);
                            if n > 0 && a.space > 0.0 {
                                job.append(" ", 0.0, tf.clone());
                            }
                            job.append(&text[range.clone()], 0.0, tf);
                        }
                        job.wrap.max_width = f32::INFINITY;
                        let has_rtl = crate::bidi::has_rtl(&job.text);
                        let slot = self.items.len();
                        let s = self.put(job, rtl, has_rtl, Align::Min, cx, cy, width, true);
                        // onto the line
                        let base = s.y / 2.0 + line[r.clone()].iter().filter_map(|a| if let What::Word(k, _) = &a.what { if let Inline::Text { fmt, .. } = &f.items[*k] { Some(fmt.size) } else { None } } else { None }).fold(0.0, f32::max) * 0.35;
                        self.items[slot].shift(vec2(0.0, up - base));
                    }
                    What::Thing(k, s, base, items) => {
                        let top = cy + match valign_of(&f.items[*k]) {
                            VAlign::Middle => up - f.strut.0 * 0.25 - s.y / 2.0,
                            VAlign::Top => 0.0,
                            VAlign::Bottom => h - s.y,
                            VAlign::Baseline => up - base,
                        };
                        if let Inline::Image(im) = &f.items[*k] {
                            let (_, key) = self.image_size(im, Some(w));
                            let link = im.link.as_ref().map(|l| self.link(l));
                            let rect = Rect::from_min_size(pos2(cx, top), *s);
                            self.items.push(Item::Image { rect, radius: corners(&im.radius, rect), key, alt: im.alt.clone(), link });
                        } else {
                            for i in &mut self.items[items.clone()] {
                                i.shift(vec2(cx, top));
                            }
                        }
                    }
                    What::Break => {}
                }
                cx += width + if rtl { lead } else { 0.0 };
            }
            cy += h;
        }
        cy - y
    }
}

fn valign_of(i: &Inline) -> VAlign {
    match i {
        Inline::Image(im) => im.valign,
        Inline::Object(b) => style_of(b).map_or(VAlign::Baseline, |s| s.valign),
        _ => VAlign::Baseline,
    }
}

fn style_of(b: &Block) -> Option<&BoxStyle> {
    match b {
        Block::Box { st, .. } => Some(st),
        Block::Table(t) => Some(&t.st),
        _ => None,
    }
}

fn float_of(b: &Block) -> Option<Side> {
    style_of(b)?.float
}

/// No padding or border between a box and its contents on this side.
fn open_side(st: &BoxStyle, i: usize) -> bool {
    st.pad[i].of(100.0) == 0.0 && st.border[i].0 == 0.0 && !st.root
}

/// Left and right padding and borders.
fn sides(st: &BoxStyle) -> f32 {
    st.pad[1].px() + st.pad[3].px() + st.border[1].0 + st.border[3].0
}

/// A `width` as the whole box's width.
fn outer(st: &BoxStyle, width: f32, w: f32) -> f32 {
    if st.border_box { width } else { width + st.pad[1].of(w) + st.pad[3].of(w) + st.border[1].0 + st.border[3].0 }
}

/// Where a box goes in the `spare` room beside it.
fn place(st: &BoxStyle, spare: f32) -> f32 {
    let k = match (st.auto[3], st.auto[1]) {
        (true, true) => 0.5,
        (true, false) => 1.0,
        (false, true) => 0.0,
        _ => st.place.to_factor(),
    };
    (spare * k).max(0.0).round()
}

/// Where a text's links ended up.
fn link_rects(g: &Galley, at: Vec2) -> Vec<(Rect, usize)> {
    let job = &g.job;
    if job.sections.iter().all(|s| s.format.expand_bg == 0.0) {
        return vec![];
    }
    // the link of every character
    let mut of: Vec<usize> = vec![];
    for s in &job.sections {
        let n = job.text[s.byte_range.start.0..s.byte_range.end.0].chars().count();
        of.extend(std::iter::repeat_n((s.format.expand_bg / LINK_STEP).round() as usize, n));
    }
    let mut out: Vec<(Rect, usize)> = vec![];
    let mut i = 0;
    for row in &g.rows {
        let mut last = 0;
        for gl in &row.row.glyphs {
            let l = of.get(i).copied().unwrap_or(0);
            i += 1;
            if l > 0 {
                let r = Rect::from_min_size(pos2(row.pos.x + gl.pos.x, row.pos.y), vec2(gl.advance_width, row.row.size.y)).translate(at);
                match out.last_mut() {
                    Some((o, k)) if last == l && *k == l - 1 => *o = o.union(r),
                    _ => out.push((r, l - 1)),
                }
            }
            last = l;
        }
        i += usize::from(row.ends_with_newline);
    }
    out
}
