//! The attachment viewer, as in Gmail: a message's pictures, PDFs, mails and texts over the
//! whole window, one at a time.

use crate::app::{Act, App};
use crate::mail::{Ev, Purpose};
use crate::model::*;
use crate::pdf::{self, Trouble};
use crate::reader::{LEFT, RIGHT};
use crate::theme::{bold, font, hex, icon, icon_font};
use crate::widgets::icon_at;
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Key, Layout, Rect, RichText, ScrollArea, Sense, TextureHandle, TextureOptions, UiBuilder, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The dark bar at the top.
const BAR: f32 = 60.0;
/// Between the pages of a PDF.
const GAP: f32 = 14.0;
/// The longest side a picture is kept at here.
const BIG: u32 = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Pdf,
    Mail,
    Text,
}

/// What a file is for the viewer, if it's something it can show. Files whose type nobody knew
/// go by their name.
pub fn kind(mime: &str, name: &str) -> Option<Kind> {
    let mime = mime.to_ascii_lowercase();
    let vague = mime.is_empty() || mime.ends_with("/octet-stream") || mime.ends_with("/x-download") || mime.ends_with("/binary") || mime.ends_with("/force-download");
    let by_name = crate::mime::mime_for(name);
    let mime = if vague || matches!(by_name, "application/pdf" | "message/rfc822") { by_name } else { mime.as_str() };
    match mime {
        "application/pdf" | "application/x-pdf" => Some(Kind::Pdf),
        "message/rfc822" => Some(Kind::Mail),
        "image/png" | "image/jpeg" | "image/jpg" | "image/pjpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/x-ms-bmp" | "image/x-icon" | "image/vnd.microsoft.icon" => Some(Kind::Picture),
        "text/plain" | "text/csv" | "text/markdown" | "text/xml" | "text/x-log" | "application/json" | "application/xml" => Some(Kind::Text),
        _ => None,
    }
}

/// What the viewer shows.
#[derive(Clone, Debug)]
pub struct Preview {
    pub msg: String,
    /// the attachments it can show: (index in the message, name, what it is)
    pub items: Vec<(usize, String, Kind)>,
    pub at: usize,
    /// 1: as big as fits
    pub zoom: f32,
    /// the mail in the viewer this was opened from: it's next when this is closed
    pub under: Option<Box<Preview>>,
}

impl Preview {
    fn now(&self) -> Option<(String, usize, String, Kind)> {
        let (idx, name, kind) = self.items.get(self.at)?;
        Some((key(&self.msg, *idx), *idx, name.clone(), *kind))
    }
}

/// What a file is called here and among the pictures (its tile has the same).
fn key(msg: &str, idx: usize) -> String {
    format!("att:{msg}:{idx}")
}

/// What the viewer has loaded. It's all let go when it's closed.
#[derive(Default)]
pub struct Viewed {
    /// the files looked at (None: it's on its way)
    files: HashMap<String, Option<Result<Arc<Vec<u8>>, String>>>,
    pic: Option<Pic>,
    pdf: Option<Pdf>,
    /// mails that were read (None: that's being done)
    mails: HashMap<String, Option<Arc<Message>>>,
    texts: HashMap<String, Arc<Vec<String>>>,
    /// what can be made bigger, as it was drawn last: how far it was scrolled, how big it was, and
    /// the window it's seen through
    view: Option<(Vec2, Vec2, Rect)>,
    /// where to scroll to in the next frame (it has got another size)
    jump: Option<Vec2>,
    /// the file that's to be printed as soon as it's here
    print: Option<String>,
}

struct Pic {
    key: String,
    /// (None: it's being unpacked)
    tex: Option<Result<TextureHandle, ()>>,
    /// one that moves
    reel: Option<crate::reel::Reel>,
}

struct Pdf {
    key: String,
    /// (None: it's being opened)
    doc: Option<Result<pdf::Doc, Trouble>>,
    /// the pages drawn so far, and how many pixels wide
    shots: HashMap<usize, (u32, TextureHandle)>,
    /// a page is being drawn
    busy: bool,
    /// pages that couldn't be drawn
    bad: HashSet<usize>,
    /// the password for it as it's typed, and whether one was tried
    password: String,
    tried: bool,
}

impl Viewed {
    /// A mail in the viewer, by the id it got here (`eml:<message>:<index of the file>`).
    pub fn message(&self, id: &str) -> Option<&Message> {
        self.mails.get(&format!("att:{}", id.strip_prefix("eml:")?))?.as_deref()
    }

    /// How far a picture or PDF is scrolled, and how big it is.
    #[cfg(test)]
    pub fn place(&self) -> (Vec2, Vec2) {
        self.view.map(|v| (v.0, v.1)).unwrap_or_default()
    }

    /// The pages of a PDF that are here, and how many pixels wide.
    #[cfg(test)]
    pub fn drawn(&self) -> Vec<(usize, u32)> {
        let mut v: Vec<_> = self.pdf.iter().flat_map(|p| p.shots.iter().map(|(i, s)| (*i, s.0))).collect();
        v.sort();
        v
    }
}

impl App {
    /// Shows an attachment; one the viewer has no use for is opened in its own app.
    pub fn open_preview(&mut self, msg: &str, att: usize) {
        let Some(m) = self.message(msg) else { return };
        let files = m.attachments.iter().enumerate().filter(|(_, a)| !a.inline);
        let items: Vec<(usize, String, Kind)> = files.filter_map(|(i, a)| Some((i, a.filename.clone(), kind(&a.mime, &a.filename)?))).collect();
        let Some(at) = items.iter().position(|x| x.0 == att) else {
            self.acts.push(Act::Download { msg: msg.to_string(), att, open: true });
            return;
        };
        let under = self.preview.take().filter(|_| msg.starts_with("eml:")).map(Box::new);
        if under.is_none() {
            self.viewed = Viewed::default();
        }
        self.preview = Some(Preview { msg: msg.to_string(), items, at, zoom: 1.0, under });
        self.look_at();
    }

    /// Gets what the viewer shows now, as far as it isn't here yet.
    fn look_at(&mut self) {
        let Some(p) = &self.preview else { return };
        let Some((key, idx, _, kind)) = p.now() else { return };
        let msg = p.msg.clone();
        let bytes = match self.viewed.files.get(&key) {
            Some(Some(Ok(b))) => b.clone(),
            Some(_) => return,
            None => {
                let Some(a) = self.message(&msg).and_then(|m| m.attachments.get(idx)).cloned() else { return };
                let Some(d) = a.data else {
                    self.viewed.files.insert(key.clone(), None);
                    self.fetch_bytes(&msg, &a.id, key, Purpose::Look);
                    return;
                };
                let d = Arc::new(d);
                self.viewed.files.insert(key.clone(), Some(Ok(d.clone())));
                d
            }
        };
        match kind {
            Kind::Picture if self.viewed.pic.as_ref().is_none_or(|p| p.key != key) => {
                self.viewed.pic = Some(Pic { key: key.clone(), tex: None, reel: None });
                self.hub.run(move || Ev::Picture { img: crate::images::decode(&bytes, BIG), reel: crate::reel::Reel::of(bytes, BIG), key });
            }
            Kind::Pdf if self.viewed.pdf.as_ref().is_none_or(|p| p.key != key) => {
                self.viewed.pdf = Some(Pdf { key: key.clone(), doc: None, shots: HashMap::new(), busy: false, bad: HashSet::new(), password: String::new(), tried: false });
                pdf::open(bytes, String::new(), key, self.hub.teller());
            }
            Kind::Mail if !self.viewed.mails.contains_key(&key) => {
                self.viewed.mails.insert(key.clone(), None);
                self.hub.run(move || {
                    let mut m = crate::eml::read(&bytes);
                    m.id = format!("eml:{}", &key["att:".len()..]);
                    Ev::MailRead { key, m: Arc::new(m) }
                });
            }
            Kind::Text if !self.viewed.texts.contains_key(&key) => {
                let charset = self.message(&msg).and_then(|m| m.attachments.get(idx)).map(|a| a.charset.clone()).unwrap_or_default();
                self.viewed.texts.insert(key, Arc::new(lines(&crate::mime::text_of(&bytes, &charset), 110)));
            }
            _ => {}
        }
    }

    /// A file for the viewer came, or didn't.
    pub fn looked(&mut self, key: String, res: Result<Vec<u8>, String>) {
        // (it was closed in the meantime)
        if !self.viewed.files.contains_key(&key) {
            return;
        }
        self.viewed.files.insert(key.clone(), Some(res.map(Arc::new)));
        if self.viewed.print.take_if(|k| *k == key).is_some() && self.preview.as_ref().and_then(|p| p.now()).is_some_and(|n| n.0 == key) {
            self.acts.push(Act::PrintFile);
        }
        // not all of them have to stay
        let size = |f: &Option<Result<Arc<Vec<u8>>, String>>| matches!(f, Some(Ok(b)) if !b.is_empty()).then(|| f.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |b| b.len())).unwrap_or(0);
        if self.viewed.files.values().map(size).sum::<usize>() > 80 * 1024 * 1024 {
            self.viewed.files.retain(|k, f| *k == key || size(f) == 0);
        }
        self.look_at();
    }

    pub fn answer_viewer(&mut self, ev: Ev) {
        let ctx = self.ctx.clone();
        match ev {
            Ev::Picture { key, img, reel } => {
                if let Some(p) = self.viewed.pic.as_mut().filter(|p| p.key == key) {
                    p.tex = Some(img.map(|i| ctx.load_texture("viewer", i, TextureOptions::LINEAR)).ok_or(()));
                    p.reel = reel;
                }
            }
            Ev::MailRead { key, m } => {
                if let Some(x) = self.viewed.mails.get_mut(&key) {
                    *x = Some(m);
                }
            }
            Ev::PdfOpened { key, res } => {
                if let Some(p) = self.viewed.pdf.as_mut().filter(|p| p.key == key) {
                    p.doc = Some(res);
                }
            }
            Ev::PdfPage { key, page, width, img } => {
                if let Some(p) = self.viewed.pdf.as_mut().filter(|p| p.key == key) {
                    p.busy = false;
                    match img {
                        Some(i) => drop(p.shots.insert(page, (width, ctx.load_texture("page", i, TextureOptions::LINEAR)))),
                        None => drop(p.bad.insert(page)),
                    }
                }
            }
            _ => {}
        }
    }

    pub fn preview_ui(&mut self, ctx: &egui::Context) {
        // (Ctrl and + make the file bigger then, not the window)
        ctx.options_mut(|o| o.zoom_with_keyboard = self.preview.is_none());
        let Some(mut p) = self.preview.clone() else {
            if !self.viewed.files.is_empty() {
                self.viewed = Viewed::default();
            }
            return;
        };
        let Some((key, idx, name, kind)) = p.now() else {
            self.preview = None;
            return;
        };
        self.look_at();
        let n = p.items.len();
        let screen = ctx.content_rect();
        let (mut close, mut go, mut by, mut zoom) = (false, 0i32, 0.0f32, 1.0f32);
        let menu = egui::Popup::is_any_open(ctx);
        if !menu {
            let typing = ctx.text_edit_focused();
            ctx.input(|i| {
                close = i.key_pressed(Key::Escape);
                if typing {
                    return;
                }
                let n = |k: Key| i.num_presses(k) as f32;
                go = n(Key::ArrowRight) as i32 - n(Key::ArrowLeft) as i32;
                let page = screen.height() - BAR - 80.0;
                by = (n(Key::ArrowDown) - n(Key::ArrowUp)) * 60.0 + (n(Key::PageDown) + n(Key::Space) - n(Key::PageUp)) * page + (n(Key::End) - n(Key::Home)) * 1e7;
                zoom = 1.25f32.powf(n(Key::Plus) + n(Key::Equals) - n(Key::Minus)) * i.zoom_delta();
                if i.modifiers.command && i.key_pressed(Key::Num0) {
                    zoom = 1.0 / p.zoom;
                }
            });
        }
        let white = Color32::WHITE;
        let glass = Color32::from_white_alpha(40);
        // whether it can be made bigger, and what page it's at
        let mut zooms = false;
        let mut page = None;
        egui::Area::new(Id::new("preview")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (r, back) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(225));
            let bar = Rect::from_min_size(r.min, vec2(r.width(), BAR));
            let area = Rect::from_min_max(bar.left_bottom(), r.max);
            let error = self.viewed.files.get(&key).and_then(|f| f.as_ref()?.as_ref().err().cloned());
            let mut child = ui.new_child(UiBuilder::new().id_salt(("viewer", &key)).max_rect(area).layout(Layout::top_down(Align::Center)));
            child.set_clip_rect(area);
            // (what gets bigger may be scrolled farther than it could a moment ago: no springing
            // back from there; and what's dragged with the mouse stays where it's let go)
            let slides = child.input(|i| i.has_touch_screen());
            let kinetic = &mut child.spacing_mut().scroll.kinetic;
            kinetic.rubber_band = false;
            if !slides {
                kinetic.decay_time = 0.0;
            }
            let ui2 = &mut child;
            let content = if let Some(e) = error {
                let again = self.say_there(ui2, area, &crate::sending::plain(&e), "", Some("Try again"));
                if again {
                    self.viewed.files.remove(&key);
                }
                Rect::NOTHING
            } else {
                match kind {
                    Kind::Picture => {
                        zooms = true;
                        self.picture_ui(ui2, area, &key, p.zoom, by)
                    }
                    Kind::Pdf => {
                        zooms = matches!(&self.viewed.pdf, Some(x) if matches!(x.doc, Some(Ok(_))));
                        let (c, pg) = self.pdf_ui(ui2, area, &key, p.zoom, by);
                        page = pg;
                        c
                    }
                    Kind::Mail => self.mail_ui(ui2, area, &key, by),
                    Kind::Text => self.letters_ui(ui2, area, &key, by),
                }
            };
            // --- the bar: back, the file's name; print, open, download
            ui.painter().rect_filled(bar, 0.0, Color32::from_black_alpha(120));
            let cy = bar.center().y;
            let spot = |x: f32| Rect::from_center_size(pos2(x, cy), vec2(42.0, 42.0));
            if icon_at(ui, spot(bar.left() + 32.0), Id::new("pv_close"), icon::BACK, "Close (Esc)", 16.0, white, glass).clicked() {
                close = true;
            }
            let badge = Rect::from_center_size(pos2(bar.left() + 78.0, cy), vec2(26.0, 26.0));
            let (color, sign) = match kind {
                Kind::Pdf => (hex(0xea4335), "PDF"),
                Kind::Picture => (hex(0xd93025), icon::PICTURE),
                Kind::Mail => (hex(0x5f6368), icon::MAIL),
                Kind::Text => (hex(0x4285f4), icon::FILE_TEXT),
            };
            ui.painter().rect_filled(badge, CornerRadius::same(5), color);
            crate::bidi::text(ui.painter(), badge.center(), Align2::CENTER_CENTER, sign, if kind == Kind::Pdf { bold(9.0) } else { icon_font(13.0) }, white);
            let g = crate::bidi::truncated(ui.painter(), &name, font(15.0), white, (bar.width() - 290.0).max(40.0));
            ui.painter().galley(pos2(badge.right() + 14.0, cy - g.size().y / 2.0), g, white);
            let mut x = bar.right() - 36.0;
            if icon_at(ui, spot(x), Id::new("pv_dl"), icon::DOWNLOAD, "Download", 16.0, white, glass).clicked() {
                self.acts.push(Act::Download { msg: p.msg.clone(), att: idx, open: false });
            }
            x -= 48.0;
            if icon_at(ui, spot(x), Id::new("pv_open"), icon::OPEN, "Open with another app", 16.0, white, glass).clicked() {
                self.acts.push(Act::Download { msg: p.msg.clone(), att: idx, open: true });
            }
            x -= 48.0;
            // (once it's there)
            let prints = match kind {
                Kind::Pdf => zooms,
                Kind::Text => false,
                _ => content != Rect::NOTHING,
            };
            if prints && icon_at(ui, spot(x), Id::new("pv_print"), icon::PRINT, "Print", 16.0, white, glass).clicked() {
                self.acts.push(Act::PrintFile);
            }
            // --- the other files of the message
            if n > 1 {
                for (d, ic, x, tip) in [(-1, icon::LEFT, r.left() + 44.0, "Previous (←)"), (1, icon::RIGHT, r.right() - 44.0, "Next (→)")] {
                    let at = Rect::from_center_size(pos2(x, area.center().y), vec2(50.0, 50.0));
                    ui.painter().circle_filled(at.center(), 25.0, Color32::from_black_alpha(150));
                    if icon_at(ui, at, Id::new(("pv_go", d)), ic, tip, 18.0, white, glass).clicked() {
                        go = d;
                    }
                }
            }
            // --- at the bottom: the page, and the size
            let mut text = vec![];
            if let Some((a, b)) = page {
                text.push(format!("Page {} of {b}", a + 1));
            }
            if n > 1 {
                text.push(format!("File {} of {n}", p.at + 1));
            }
            let g = crate::bidi::no_wrap(ui.painter(), text.join("   ·   "), font(13.0), white);
            let w = if text.is_empty() { 0.0 } else { g.size().x + 32.0 } + if zooms { 124.0 } else { 0.0 };
            let foot = Rect::from_center_size(pos2(r.center().x, r.bottom() - 34.0), vec2(w, 40.0));
            if w > 0.0 {
                ui.painter().rect_filled(foot, 20.0, Color32::from_black_alpha(200));
                // (so that a click between the buttons isn't one on the dark)
                ui.interact(foot, Id::new("pv_foot"), Sense::click());
                ui.painter().galley(pos2(foot.left() + 16.0, foot.center().y - g.size().y / 2.0), g, white);
            }
            if zooms {
                let steps = [(icon::ZOOM_OUT, "Zoom out (-)", 0.8), (icon::SEARCH, "Fit to the window (Ctrl+0)", 1.0 / p.zoom), (icon::ZOOM_IN, "Zoom in (+)", 1.25)];
                for (i, (ic, tip, k)) in steps.into_iter().enumerate() {
                    let at = Rect::from_center_size(pos2(foot.right() - 104.0 + i as f32 * 40.0, foot.center().y), vec2(34.0, 34.0));
                    if icon_at(ui, at, Id::new(("pv_zoom", i)), ic, tip, 14.0, white, glass).clicked() {
                        zoom = k;
                    }
                }
            }
            // a click on the dark around it closes it
            let pointer = ui.input(|i| i.pointer.interact_pos());
            if back.clicked() && !menu && pointer.is_some_and(|q| !content.contains(q) && !bar.contains(q)) {
                close = true;
            }
        });
        // (menus of the mail in it are above it)
        if !egui::Popup::is_any_open(ctx) {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, Id::new("preview")));
        }
        if close {
            self.preview = p.under.take().map(|b| *b);
            return;
        }
        if go != 0 && n > 1 {
            p.at = (p.at as i32 + go).rem_euclid(n as i32) as usize;
            p.zoom = 1.0;
            (self.viewed.view, self.viewed.jump) = (None, None);
            self.preview = Some(p);
            self.look_at();
            ctx.request_repaint();
        } else if zooms && zoom != 1.0 {
            let was = p.zoom;
            p.zoom = (was * zoom).clamp(0.2, 10.0);
            if (p.zoom - 1.0).abs() < 0.04 {
                p.zoom = 1.0;
            }
            self.viewed.jump = self.stay(ctx, p.zoom / was);
            self.preview = Some(p);
            ctx.request_repaint();
        }
    }

    /// Where to scroll to when the file gets `k` times as big: what's under the mouse stays there
    /// if its wheel did it, otherwise what's in the middle.
    fn stay(&self, ctx: &egui::Context, k: f32) -> Option<Vec2> {
        let (offset, size, view) = self.viewed.view?;
        let mouse = ctx.input(|i| i.pointer.hover_pos().filter(|p| i.zoom_delta() != 1.0 && view.contains(*p)));
        let at = mouse.unwrap_or(view.center()) - view.min;
        // (something small is in the middle of the window, with room around it)
        let room = |s: Vec2| ((view.size() - s) / 2.0).max(Vec2::ZERO);
        Some(((offset + at - room(size)) * k + room(size * k) - at).max(Vec2::ZERO))
    }

    /// Something to say instead of the file. Whether its button was pressed.
    fn say_there(&self, ui: &mut egui::Ui, area: Rect, text: &str, more: &str, button: Option<&str>) -> bool {
        let c = area.center();
        crate::bidi::text(ui.painter(), c - vec2(0.0, 22.0), Align2::CENTER_CENTER, text, font(16.0), Color32::WHITE);
        if !more.is_empty() {
            crate::bidi::text(ui.painter(), c + vec2(0.0, 6.0), Align2::CENTER_CENTER, more, font(13.0), Color32::from_gray(190));
        }
        let Some(b) = button else { return false };
        let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(c + vec2(0.0, 40.0), vec2(200.0, 40.0))).layout(Layout::top_down(Align::Center)));
        crate::widgets::pill(&mut child, b, None, [Color32::from_gray(60); 2], Color32::WHITE).clicked()
    }

    fn picture_ui(&mut self, ui: &mut egui::Ui, area: Rect, key: &str, zoom: f32, by: f32) -> Rect {
        let inner = area.shrink2(vec2(90.0, 20.0));
        // as big as fits, but not bigger than it is
        let fit = |s: Vec2| s * (inner.width() / s.x).min(inner.height() / s.y).min(1.0);
        if let Some(Pic { tex: Some(Ok(t)), reel, .. }) = self.viewed.pic.as_mut().filter(|p| p.key == key) {
            reel.take_if(|r| !r.play(ui.ctx(), t));
        }
        let tex = match self.viewed.pic.as_ref().filter(|p| p.key == key).and_then(|p| p.tex.as_ref()) {
            Some(Ok(t)) => t.clone(),
            Some(Err(())) => {
                self.say_there(ui, area, "This picture can't be shown.", "Open it with another app (at the top right).", None);
                return Rect::NOTHING;
            }
            // until it's here: the one from its tile
            None if self.images.known(key) && self.images.get(key).is_some() => {
                let Some((t, s)) = self.images.get(key) else { return Rect::NOTHING };
                let r = Rect::from_center_size(area.center(), fit(s) * zoom);
                egui::Image::new((t.id(), r.size())).paint_at(ui, r);
                return r;
            }
            None => {
                spinner(ui, area);
                return Rect::NOTHING;
            }
        };
        let size = fit(tex.size_vec2()) * zoom;
        let mut content = Rect::NOTHING;
        let out = self.sliding(("pv_pic", key)).show(ui, |ui| {
            ui.scroll_with_delta(vec2(0.0, -by));
            let (all, _) = ui.allocate_exact_size(size.max(ui.available_size()), Sense::hover());
            content = Rect::from_center_size(all.center(), size);
            egui::Image::new((tex.id(), size)).paint_at(ui, content);
        });
        self.viewed.view = Some((out.state.offset(), size, out.inner_rect));
        content
    }

    /// What's bigger than the window can be dragged around in it.
    fn sliding(&mut self, salt: (&str, &str)) -> ScrollArea {
        let s = ScrollArea::both().id_salt(salt).auto_shrink([false, false]).scroll_source(egui::scroll_area::ScrollSource::ALL);
        match self.viewed.jump.take() {
            Some(o) => s.scroll_offset(o),
            None => s,
        }
    }

    /// The pages under each other. Where they are, and which one is in the middle, of how many.
    fn pdf_ui(&mut self, ui: &mut egui::Ui, area: Rect, key: &str, zoom: f32, by: f32) -> (Rect, Option<(usize, usize)>) {
        let nothing = (Rect::NOTHING, None);
        let Some(mut pdf) = self.viewed.pdf.take().filter(|p| p.key == key) else {
            spinner(ui, area);
            return nothing;
        };
        let doc = match pdf.doc.take() {
            None => {
                spinner(ui, area);
                self.viewed.pdf = Some(pdf);
                return nothing;
            }
            Some(Err(e)) => {
                pdf.doc = Some(Err(e.clone()));
                let card = match e {
                    Trouble::Locked => self.locked_ui(ui, area, &mut pdf),
                    Trouble::Broken(e) => {
                        self.say_there(ui, area, &e, "Open it with another app (at the top right).", None);
                        Rect::NOTHING
                    }
                };
                self.viewed.pdf = Some(pdf);
                return (card, None);
            }
            Some(Ok(d)) => d,
        };
        let ppp = ui.pixels_per_point();
        let widest = doc.pages.iter().map(|p| p.0).fold(1.0, f32::max);
        let full = (area.width() - 180.0).clamp(200.0, 920.0) * zoom;
        let gap = GAP * zoom;
        let sizes: Vec<Vec2> = doc.pages.iter().map(|(w, h)| vec2(w / widest * full, h / widest * full)).collect();
        let size = vec2(full, sizes.iter().map(|s| s.y + gap).sum::<f32>() + gap * 5.0);
        let (mut content, mut middle, mut seen) = (Rect::NOTHING, 0, vec![]);
        let out = self.sliding(("pv_pdf", key)).show(ui, |ui| {
            ui.scroll_with_delta(vec2(0.0, -by));
            let view = ui.clip_rect();
            let (all, _) = ui.allocate_exact_size(vec2(size.x.max(ui.available_width()), size.y), Sense::hover());
            content = Rect::from_min_size(pos2(all.center().x - full / 2.0, all.top()), size);
            let mut y = all.top() + gap;
            for (i, s) in sizes.iter().enumerate() {
                let r = Rect::from_min_size(pos2(all.center().x - s.x / 2.0, y), *s);
                y += s.y + gap;
                if r.top() - gap <= view.center().y {
                    middle = i;
                }
                if !r.intersects(view) {
                    continue;
                }
                seen.push(i);
                ui.painter().rect_filled(r, 0.0, Color32::WHITE);
                match pdf.shots.get(&i) {
                    Some((_, t)) => egui::Image::new((t.id(), r.size())).paint_at(ui, r),
                    None if pdf.bad.contains(&i) => drop(crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, "This page can't be shown.", font(14.0), Color32::from_gray(90))),
                    None => drop(ui.put(Rect::from_center_size(r.intersect(view).center(), vec2(30.0, 30.0)), egui::Spinner::new().size(26.0).color(Color32::from_gray(150)))),
                }
            }
        });
        self.viewed.view = Some((out.state.offset(), size, out.inner_rect));
        // the pages on the screen are drawn first, then the ones around them; as sharp as they're
        // shown, up to a point
        let (first, last) = (seen.first().copied().unwrap_or(0), seen.last().copied().unwrap_or(0));
        let near = seen.iter().copied().chain([last + 1, last + 2]).chain(first.checked_sub(1)).filter(|i| *i < sizes.len());
        // (and no longer than a picture may be: some "pages" are a whole web site)
        let width = |i: usize| {
            let (w, h) = doc.pages[i];
            (sizes[i].x * ppp).round().min(8000.0 * w / h).clamp(8.0, 3000.0) as u32
        };
        if !pdf.busy {
            if let Some(i) = near.into_iter().find(|i| !pdf.bad.contains(i) && pdf.shots.get(i).is_none_or(|s| s.0 != width(*i))) {
                pdf.busy = true;
                doc.draw(i, width(i));
            }
        }
        pdf.shots.retain(|i, _| *i + 3 >= first && *i <= last + 5);
        let n = sizes.len();
        pdf.doc = Some(Ok(doc));
        self.viewed.pdf = Some(pdf);
        (content, Some((middle, n)))
    }

    /// A PDF that's locked with a password, as those of banks are.
    fn locked_ui(&mut self, ui: &mut egui::Ui, area: Rect, pdf: &mut Pdf) -> Rect {
        let pal = self.pal;
        let card = Rect::from_center_size(area.center() - vec2(0.0, 40.0), vec2(420.0, 226.0));
        ui.painter().rect_filled(card, 16.0, pal.panel);
        let mut c = ui.new_child(UiBuilder::new().max_rect(card.shrink(28.0)).layout(Layout::top_down(Align::Min)));
        let ui = &mut c;
        ui.label(RichText::new("Password required").font(bold(18.0)).color(pal.text));
        ui.add_space(6.0);
        let (text, color) = if pdf.tried { ("That's not the password. Please try again.", pal.red) } else { ("This file is protected. Enter its password to open it.", pal.dim) };
        ui.label(RichText::new(text).font(font(14.0)).color(color));
        ui.add_space(16.0);
        let id = Id::new("pv_password");
        let known = ui.data(|d| d.get_temp::<String>(id)).as_deref() == Some(pdf.key.as_str());
        let mut go = false;
        Frame::new().fill(pal.field).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
            let resp = ui.add(egui::TextEdit::singleline(&mut pdf.password).id(id.with("box")).password(true).font(font(15.0)).text_color(pal.text).frame(Frame::NONE).hint_text("Password").vertical_align(Align::Center).desired_width(f32::INFINITY));
            if !known {
                resp.request_focus();
                ui.data_mut(|d| d.insert_temp(id, pdf.key.clone()));
            }
            go = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        });
        ui.add_space(16.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| go |= crate::widgets::main_btn(ui, &pal, !pdf.password.is_empty(), "Open"));
        if let (true, false, Some(Some(Ok(b)))) = (go, pdf.password.is_empty(), self.viewed.files.get(&pdf.key)) {
            (pdf.doc, pdf.tried) = (None, true);
            pdf::open(b.clone(), pdf.password.clone(), pdf.key.clone(), self.hub.teller());
            // (into the box again if it's the wrong one)
            ui.data_mut(|d| d.remove::<String>(id));
        }
        card
    }

    /// A mail that came as a file, on a sheet of paper. Where that is.
    fn mail_ui(&mut self, ui: &mut egui::Ui, area: Rect, key: &str, by: f32) -> Rect {
        let Some(Some(m)) = self.viewed.mails.get(key).cloned() else {
            spinner(ui, area);
            return Rect::NOTHING;
        };
        let pal = self.pal;
        let sheet = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(24.0);
            let subject = if m.subject.trim().is_empty() { "(no subject)" } else { m.subject.as_str() };
            let g = crate::bidi::galley(ui.painter(), subject, font(22.0), pal.text, ui.available_width() - LEFT - RIGHT, 4);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            let left = r.left() + LEFT;
            ui.painter().galley(pos2(crate::bidi::draw_x(&g, left, left + g.size().x), r.top()), g, pal.text);
            ui.add_space(10.0);
            let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
            self.header_ui(ui, hr, &m, true);
            ui.add_space(6.0);
            self.body_ui(ui, &m, LEFT, RIGHT);
            self.attachments_ui(ui, &m);
            ui.add_space(36.0);
        };
        paper(ui, area, ("pv_mail", key), 900.0, pal.panel, by, sheet)
    }

    fn letters_ui(&mut self, ui: &mut egui::Ui, area: Rect, key: &str, by: f32) -> Rect {
        let Some(lines) = self.viewed.texts.get(key).cloned() else {
            spinner(ui, area);
            return Rect::NOTHING;
        };
        let pal = self.pal;
        let row = 19.0;
        let f = |t: &str| egui::FontId::new(13.5, crate::fonts::face(crate::fonts::MONO, 400, false, t).0);
        paper(ui, area, ("pv_text", key), 940.0, pal.panel, by, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines.len() as f32 * row + 64.0), Sense::hover());
            let (top, view) = (r.top() + 32.0, ui.clip_rect());
            let from = ((view.top() - top) / row).floor().max(0.0) as usize;
            let to = (((view.bottom() - top) / row).ceil().max(0.0) as usize).min(lines.len());
            for (i, l) in lines.iter().enumerate().take(to).skip(from) {
                let y = top + i as f32 * row;
                // (each line from the side it's read from)
                let (x, side) = if crate::bidi::starts_rtl(l) { (r.right() - 36.0, Align2::RIGHT_TOP) } else { (r.left() + 36.0, Align2::LEFT_TOP) };
                crate::bidi::text(ui.painter(), pos2(x, y), side, l, f(l), pal.text);
            }
        })
    }

    /// "Print" in the viewer.
    pub fn print_viewed(&mut self) {
        let Some((key, idx, name, kind)) = self.preview.as_ref().and_then(|p| p.now()) else { return };
        let bytes = match self.viewed.files.get(&key) {
            Some(Some(Ok(b))) => b.clone(),
            // (what's to be seen is the small one from its tile: as soon as the file is here)
            Some(None) => {
                self.viewed.print = Some(key);
                return;
            }
            _ => return,
        };
        match kind {
            Kind::Mail => self.print_message(&format!("eml:{}", &key["att:".len()..])),
            Kind::Pdf => {
                let password = self.viewed.pdf.as_ref().map(|p| p.password.clone()).unwrap_or_default();
                self.print_file(&name, crate::print::File::Pdf { bytes, password });
            }
            Kind::Picture => {
                let msg = self.preview.as_ref().map(|p| p.msg.clone()).unwrap_or_default();
                let mime = self.message(&msg).and_then(|m| m.attachments.get(idx)).map(|a| a.mime.clone()).unwrap_or_default();
                let mime = if mime.starts_with("image/") { mime } else { crate::mime::mime_for(&name).to_string() };
                self.print_file(&name, crate::print::File::Picture { bytes, mime });
            }
            Kind::Text => {}
        }
    }
}

fn spinner(ui: &mut egui::Ui, area: Rect) {
    ui.put(Rect::from_center_size(area.center(), vec2(40.0, 40.0)), egui::Spinner::new().size(36.0).color(Color32::WHITE));
}

/// A sheet of paper in the middle that's scrolled as a whole. Where it is.
fn paper(ui: &mut egui::Ui, area: Rect, salt: (&str, &str), width: f32, color: Color32, by: f32, draw: impl FnOnce(&mut egui::Ui)) -> Rect {
    let w = width.min(area.width() - 40.0);
    let mut r = Rect::NOTHING;
    ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(ui, |ui| {
        ui.scroll_with_delta(vec2(0.0, -by));
        ui.add_space(16.0);
        let back = ui.painter().add(egui::Shape::Noop);
        let min = pos2(area.center().x - w / 2.0, ui.cursor().top());
        let mut c = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(min, vec2(w, area.height()))).layout(Layout::top_down(Align::Min)));
        draw(&mut c);
        r = Rect::from_min_max(min, pos2(min.x + w, c.min_rect().bottom().max(min.y + 160.0)));
        ui.painter().set(back, egui::epaint::RectShape::filled(r, 12.0, color));
        ui.allocate_rect(r, Sense::hover());
        ui.add_space(64.0);
    });
    r
}

/// A text in lines, with long ones cut into pieces of up to `n` letters.
fn lines(text: &str, n: usize) -> Vec<String> {
    let mut out = vec![];
    for l in text.lines() {
        let l = l.trim_end().replace('\t', "    ");
        let mut rest: Vec<char> = l.chars().filter(|c| !c.is_control()).collect();
        while rest.len() > n {
            // (between two words, if there's a place)
            let at = rest[..n].iter().rposition(|c| *c == ' ').filter(|p| *p > n / 2).map_or(n, |p| p + 1);
            let tail = rest.split_off(at);
            out.push(rest.iter().collect());
            rest = tail;
        }
        out.push(rest.iter().collect());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        for (mime, name, want) in [
            ("image/jpeg", "a", Some(Kind::Picture)),
            ("application/octet-stream", "photo.JPG", Some(Kind::Picture)),
            ("application/octet-stream", "Bill.PDF", Some(Kind::Pdf)),
            ("application/x-something", "Bill.pdf", Some(Kind::Pdf)),
            ("", "notes.txt", Some(Kind::Text)),
            ("message/rfc822", "FW: hello", Some(Kind::Mail)),
            ("application/octet-stream", "x.eml", Some(Kind::Mail)),
            ("text/html", "page.html", None),
            ("application/octet-stream", "setup.exe", None),
            ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "a.docx", None),
            ("image/heic", "a.heic", None),
        ] {
            assert_eq!(kind(mime, name), want, "{mime} {name}");
        }
    }

    #[test]
    fn long_lines() {
        assert_eq!(lines("one\r\n\r\n\ttwo  \n", 10), ["one", "", "    two"]);
        assert_eq!(lines("aaaa bbbb cccc dddd", 10), ["aaaa bbbb ", "cccc dddd"]);
        assert_eq!(lines(&"x".repeat(25), 10).iter().map(|l| l.len()).collect::<Vec<_>>(), [10, 10, 5]);
    }
}
