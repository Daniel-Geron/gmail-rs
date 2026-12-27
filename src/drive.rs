//! The whole window without showing it, for tests: its keyboard, its mouse and pictures of it.
//! What to click on is found by what's written there, so a test reads like what a person does.

use crate::app::App;
use crate::backend::App as _;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2, vec2};
use std::time::{Duration, Instant};

/// The app's clock goes on by this much in one frame at most (seconds).
const LONGEST: f64 = 0.12;

pub struct Win {
    pub ctx: Context,
    pub app: App,
    /// The app's clock, and when the frame before was.
    now: f64,
    last: Instant,
    /// app seconds in a real second (tests don't have all day)
    /// whether it's the window in front
    pub front: bool,
    /// how big a texture may be: egui's picture of all letters is never bigger
    pub side: usize,
    speed: f64,
    size: Vec2,
    tex: std::cell::RefCell<crate::raster::Textures>,
    shapes: Vec<egui::epaint::ClippedShape>,
    ppp: f32,
    dropped: Vec<std::path::PathBuf>,
    /// The clock stands still.
    still: bool,
    /// The text that was copied last.
    pub copied: String,
    said: String,
    /// How long the app took for the last frame (without drawing it).
    pub took: Duration,
    /// The last things that were done, for when a test fails.
    did: std::collections::VecDeque<String>,
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

impl Win {
    pub fn new(speed: f64, make: impl FnOnce(&Context) -> App) -> Win {
        let ctx = Context::default();
        ctx.all_styles_mut(|s| s.animation_time = crate::anim::DUR);
        crate::motion::init();
        ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
        // (an empty frame, so that the clock is running when the app starts)
        let mut tex = crate::raster::Textures::default();
        let mut out = ctx.run_ui(RawInput { time: Some(10.0), max_texture_side: Some(8192), ..Default::default() }, |_| {});
        for (id, d) in &out.textures_delta.set {
            d.iter().for_each(|d| tex.set(*id, d));
        }
        out.textures_delta.clear();
        let app = make(&ctx);
        let mut w = Win { ctx, app, now: 10.0, last: Instant::now(), front: true, side: 8192, speed, size: vec2(1400.0, 880.0), tex: tex.into(), shapes: vec![], ppp: 1.0, dropped: vec![], still: false, copied: String::new(), said: String::new(), took: Duration::ZERO, did: Default::default() };
        w.frame(vec![]);
        w
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        self.size = vec2(w, h);
        self.run(0.1);
    }

    /// Files dropped on the window.
    pub fn drop_files(&mut self, files: Vec<std::path::PathBuf>) {
        self.dropped = files;
        self.frame(vec![]);
    }

    /// One frame with these events.
    pub fn frame(&mut self, events: Vec<Event>) {
        std::thread::sleep(Duration::from_millis(8));
        // On a busy PC a frame takes long. The clock doesn't go on for all of that, or what stays
        // for some seconds only would be gone after a few frames.
        let passed = std::mem::replace(&mut self.last, Instant::now()).elapsed().as_secs_f64() * self.speed;
        if !self.still {
            self.now += passed.min(LONGEST);
        }
        let dropped_files = std::mem::take(&mut self.dropped).into_iter().map(|p| std::sync::Arc::new(Dropped(p)) as egui::DroppedFileHandle).collect();
        let raw = RawInput { dropped_files, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.now), focused: self.front, events, max_texture_side: Some(self.side), ..Default::default() };
        if !raw.events.is_empty() {
            self.note(format!("{:?}", raw.events));
        }
        let app = &mut self.app;
        let start = Instant::now();
        let mut out = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx());
            app.ui(ui);
            crate::press::end_frame(ui.ctx());
            crate::motion::end_frame(ui.ctx());
        });
        self.took = start.elapsed();
        for (id, d) in &out.textures_delta.set {
            d.iter().for_each(|d| self.tex.borrow_mut().set(*id, d));
        }
        for id in &out.textures_delta.free {
            self.tex.borrow_mut().free(*id);
        }
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = t.clone();
                self.ctx.data_mut(|d| d.insert_temp(crate::sys::copied(), t.clone()));
            }
        }
        (self.shapes, self.ppp) = (out.shapes, out.pixels_per_point);
        if let Some(t) = self.app.toasts.last() {
            self.said = t.text.clone();
        }
        // (two things with one name: a click on one could count for the other)
        if let Some(t) = self.texts().iter().find(|t| t.contains("use of widget ID")) {
            self.shot("clash");
            panic!("{t}");
        }
    }

    fn note(&mut self, what: String) {
        self.did.push_back(format!("{:.2} {}", self.now, what.chars().take(170).collect::<String>()));
        if self.did.len() > 60 {
            self.did.pop_front();
        }
    }

    /// How things stand and what was done before: a failed test says it, and leaves a picture.
    pub fn tell(&self, name: &str) {
        let a = &self.app;
        let seen: Vec<String> = self.seen().into_iter().filter(|t| t.0.chars().count() > 1).map(|(t, r)| format!("{t:?} {:.0},{:.0}", r.left(), r.top())).collect();
        println!("---- at {:.2} ----\nfolder {:?}, open {:?}, popup {}, {} being written, {} being sent, {} busy", self.now, a.folder, a.open, a.popup.as_ref().map_or("none".into(), |p| format!("{:.120}", format!("{:?}", std::mem::discriminant(p)))), a.composes.len(), a.sends.len(), a.hub.busy.load(std::sync::atomic::Ordering::SeqCst));
        println!("focus {:?}\ntoasts {:?}", self.ctx.memory(|m| m.focused()), a.toasts.iter().map(|t| (&t.text, t.until)).collect::<Vec<_>>());
        println!("done before:\n  {}", self.did.iter().cloned().collect::<Vec<_>>().join("\n  "));
        println!("on screen: {}", seen.join(" | "));
        self.shot(&format!("failed-{name}"));
    }

    /// Goes on for this long (app time), for a frame at least.
    pub fn run(&mut self, secs: f64) {
        let end = self.now + secs;
        self.frame(vec![]);
        while self.now < end {
            self.frame(vec![]);
        }
    }

    /// Goes on until it's so, or for this long (real time). Says whether it's so.
    pub fn until(&mut self, secs: f64, f: impl Fn(&App) -> bool) -> bool {
        self.wait(secs, |w| f(&w.app))
    }

    /// The same with something on the screen.
    pub fn until_seen(&mut self, secs: f64, text: &str) {
        assert!(self.wait(secs, |w| w.sees(text)), "{text:?} isn't there: {:#?}", self.texts());
    }

    /// (Meanwhile the app's clock isn't faster than a real one: what's waited for isn't either, and
    /// what stays on the screen for some seconds only would be gone.)
    fn wait(&mut self, secs: f64, f: impl Fn(&Win) -> bool) -> bool {
        let speed = std::mem::replace(&mut self.speed, 1.0);
        let end = Instant::now() + Duration::from_secs_f64(secs);
        let mut there = f(self);
        while !there && Instant::now() <= end {
            self.frame(vec![]);
            there = f(self);
        }
        self.speed = speed;
        there
    }

    /// Until nothing is being loaded, saved or sent.
    pub fn settle(&mut self) {
        let done = self.until(60.0, |a| a.hub.busy.load(std::sync::atomic::Ordering::SeqCst) == 0);
        assert!(done, "it never comes to rest");
        self.run(0.4);
    }

    // ------------------------------------------------------------------ keyboard and mouse

    /// "Enter", "ctrl+Enter", "shift+Tab"…
    pub fn key(&mut self, name: &str) {
        self.frame(crate::backend::key_events(name));
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    pub fn keys(&mut self, names: &[&str]) {
        names.iter().for_each(|n| self.key(n));
    }

    /// A letter after another; a new line is the Enter key.
    pub fn write(&mut self, text: &str) {
        for c in text.chars() {
            if c == '\n' {
                self.key("Enter");
            } else {
                self.frame(vec![Event::Text(c.to_string())]);
            }
        }
        self.frame(vec![]);
    }

    /// Shortcut keys with a letter come as a key and as text, like on a real keyboard.
    pub fn press(&mut self, letter: char) {
        let mut ev = crate::backend::key_events(&letter.to_ascii_uppercase().to_string());
        ev.insert(1.min(ev.len()), Event::Text(letter.to_string()));
        self.frame(ev);
        self.frame(vec![]);
    }

    pub fn paste(&mut self, text: &str) {
        self.frame(vec![Event::Paste(text.into())]);
        self.frame(vec![]);
    }

    pub fn hover(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
        self.frame(vec![]);
    }

    fn button(&mut self, p: Pos2, button: PointerButton, modifiers: Modifiers) {
        self.hover(p);
        for pressed in [true, false] {
            self.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerButton { pos: p, button, pressed, modifiers }]);
        }
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    /// A click by somebody who takes their time to let go.
    pub fn slow_click(&mut self, p: Pos2, secs: f64) {
        self.hover(p);
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![b(true)]);
        self.run(secs);
        self.frame(vec![b(false)]);
        self.frame(vec![]);
    }

    pub fn click(&mut self, p: Pos2) {
        self.button(p, PointerButton::Primary, Modifiers::NONE);
    }

    /// Two clicks at the same moment (however long a busy PC takes for them).
    pub fn double_click(&mut self, p: Pos2) {
        self.clicks(p, 2);
    }

    /// So many clicks in a row.
    pub fn clicks(&mut self, p: Pos2, n: usize) {
        // (the click before isn't one of them)
        self.run(1.0);
        self.still = true;
        (0..n).for_each(|_| self.click(p));
        self.still = false;
    }

    pub fn click_with(&mut self, p: Pos2, m: Modifiers) {
        self.button(p, PointerButton::Primary, m);
    }

    pub fn right_click(&mut self, p: Pos2) {
        self.button(p, PointerButton::Secondary, Modifiers::NONE);
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2) {
        self.hover(from);
        let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![b(from, true)]);
        for k in 1..=8 {
            self.frame(vec![Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))]);
        }
        self.frame(vec![b(to, false)]);
        self.frame(vec![]);
    }

    /// Drags something onto what says `text`, which may only come up once something is dragged.
    pub fn drag_onto(&mut self, from: Pos2, text: &str) {
        self.hover(from);
        let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![b(from, true)]);
        self.hover(from + vec2(-12.0, 4.0));
        self.hover(from + vec2(-24.0, 8.0));
        if self.find(text).is_none() {
            let more = self.at("More");
            self.hover(more);
            self.run(0.6);
        }
        let to = self.at(text);
        self.hover(from + (to - from) / 2.0);
        self.hover(to);
        self.frame(vec![b(to, false)]);
        self.frame(vec![]);
    }

    pub fn wheel(&mut self, dy: f32) {
        self.scroll(vec2(0.0, dy), Modifiers::NONE);
    }

    pub fn scroll(&mut self, delta: Vec2, modifiers: Modifiers) {
        self.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers }]);
        self.run(0.3);
    }

    // ------------------------------------------------------------------ what's on the screen

    /// Every text that can be seen, in the order it's painted, and where.
    pub fn seen(&self) -> Vec<(String, Rect)> {
        fn go(s: &Shape, clip: Rect, out: &mut Vec<(String, Rect)>) {
            match s {
                Shape::Text(t) => {
                    let r = t.galley.rect.translate(t.pos.to_vec2());
                    let text: String = t.galley.text().chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect();
                    if !text.trim().is_empty() && t.opacity_factor > 0.05 && clip.intersect(r).is_positive() {
                        out.push((text, r));
                    }
                }
                Shape::Vec(v) => v.iter().for_each(|s| go(s, clip, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        self.shapes.iter().for_each(|s| go(&s.shape, s.clip_rect.intersect(screen), &mut out));
        out
    }

    pub fn texts(&self) -> Vec<String> {
        self.seen().into_iter().map(|t| t.0).collect()
    }

    /// Where that's written: exactly that if there is such a text, else a longer one with it in
    /// it. The one on top counts (a menu's, not the one under it).
    pub fn find(&self, text: &str) -> Option<Rect> {
        let all = self.seen();
        all.iter().rev().find(|t| t.0.trim() == text).or_else(|| all.iter().rev().find(|t| t.0.contains(text))).map(|t| t.1)
    }

    /// The middle of a word within a longer text (a line of a mail).
    pub fn word(&self, word: &str) -> Pos2 {
        fn go(s: &Shape, word: &str) -> Option<Pos2> {
            match s {
                Shape::Text(t) => {
                    let text = t.galley.text();
                    let from = text[..text.find(word)?].chars().count();
                    let at = |n: usize| t.galley.pos_from_cursor(egui::text::CCursor::new(n));
                    let (a, b) = (at(from), at(from + word.chars().count()));
                    Some(t.pos + ((a.center() + b.center().to_vec2()) / 2.0).to_vec2())
                }
                Shape::Vec(v) => v.iter().rev().find_map(|s| go(s, word)),
                _ => None,
            }
        }
        self.shapes.iter().rev().find_map(|s| go(&s.shape, word)).unwrap_or_else(|| panic!("{word:?} isn't there: {:?}", self.texts()))
    }

    pub fn sees(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    /// Where that is; it has to be there.
    pub fn at(&self, text: &str) -> Pos2 {
        match self.find(text) {
            Some(r) => r.center(),
            None => {
                self.shot("missing");
                panic!("{text:?} isn't there: {:#?}", self.texts());
            }
        }
    }

    /// Clicks on what's written there.
    pub fn tap(&mut self, text: &str) {
        self.note(format!("tap {text:?}"));
        let p = self.at(text);
        self.click(p);
    }

    /// The page or file with this in its name that was opened last (in its own app). Tests run side
    /// by side: it has to be something only this one opens.
    pub fn launched(&self, what: &str) -> String {
        crate::sys::LAUNCHED.lock().unwrap().iter().rfind(|l| l.contains(what)).cloned().unwrap_or_default()
    }

    /// The last of the messages at the bottom left.
    pub fn toast(&self) -> String {
        self.app.toasts.last().map(|t| t.text.clone()).unwrap_or_default()
    }

    /// The last one there was, even if it's gone by now: for when there was something to wait for.
    pub fn said(&self) -> &str {
        &self.said
    }

    /// What's on the screen: how wide and high it is, and its pixels.
    pub fn picture(&self) -> (usize, usize, Vec<u32>) {
        let prims = self.ctx.tessellate(self.shapes.clone(), self.ppp);
        let (w, h) = ((self.size.x * self.ppp) as usize, (self.size.y * self.ppp) as usize);
        let mut buf = vec![0u32; w * h];
        crate::raster::paint_frame(&mut buf, w, h, crate::ground::Ground::of(&self.ctx), &mut self.tex.borrow_mut(), &prims, self.ppp);
        (w, h, buf)
    }

    /// What color is on the screen there.
    pub fn color(&self, p: egui::Pos2) -> [u8; 3] {
        let (w, _, buf) = self.picture();
        let c = buf[(p.y * self.ppp) as usize * w + (p.x * self.ppp) as usize];
        [(c >> 16) as u8, (c >> 8) as u8, c as u8]
    }

    /// How long drawing what's on the screen takes.
    pub fn draw_time(&self) -> Duration {
        let start = Instant::now();
        std::hint::black_box(self.picture());
        start.elapsed()
    }

    /// `<GM_UI_SHOTS>/<name>.png`, if that's set.
    pub fn shot(&self, name: &str) {
        let Some(dir) = std::env::var_os("GM_UI_SHOTS") else { return };
        let (w, h, buf) = self.picture();
        let img = image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
            let p = buf[y as usize * w + x as usize];
            image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
        });
        img.save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
}
