//! Pictures in mail and profile pictures: fetched by a few worker threads (newest request
//! first), cached on disk, decoded and shrunk off the UI thread. Textures that haven't been
//! drawn for a while are freed, so memory stays flat.

use crate::reel::Reel;
use base64::Engine;
use egui::{Color32, ColorImage, TextureHandle, TextureOptions, Vec2};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

type Job = Box<dyn FnOnce() + Send>;

#[derive(Clone)]
pub struct Pool {
    q: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
}

impl Pool {
    pub fn new(threads: usize) -> Pool {
        let q: Arc<(Mutex<VecDeque<Job>>, Condvar)> = Arc::default();
        for _ in 0..threads {
            let q = q.clone();
            std::thread::spawn(move || {
                loop {
                    let job = {
                        let mut g = q.0.lock().unwrap();
                        loop {
                            if let Some(j) = g.pop_back() {
                                break j;
                            }
                            g = q.1.wait(g).unwrap();
                        }
                    };
                    job();
                }
            });
        }
        Pool { q }
    }

    pub fn push(&self, job: impl FnOnce() + Send + 'static) {
        let mut g = self.q.0.lock().unwrap();
        g.push_back(Box::new(job));
        while g.len() > 400 {
            g.pop_front();
        }
        self.q.1.notify_one();
    }
}

enum Entry {
    Loading,
    Ready(TextureHandle, u64),
    /// it couldn't be had: when that was, and how often it was tried (`NEVER`: it's no picture)
    Failed(Instant, u32),
}

const NEVER: u32 = u32::MAX;

impl Entry {
    /// Whether it's time to try again: there was no connection, or the server was busy.
    fn again(&self) -> bool {
        match self {
            Entry::Failed(at, n) if *n != NEVER => at.elapsed().as_secs() >= [15, 60, 600, 3600][(*n as usize).clamp(1, 4) - 1],
            _ => false,
        }
    }
}

/// What became of a picture (and its frames, if it moves): whether it's worth to try again later,
/// if it isn't one.
type Made = Result<(ColorImage, Option<Reel>), bool>;

pub struct Images {
    ctx: egui::Context,
    pool: Pool,
    map: HashMap<String, Entry>,
    /// the ones that move
    reels: HashMap<String, Reel>,
    /// how often those that failed were tried
    tried: HashMap<String, u32>,
    tx: Sender<(String, Made)>,
    rx: Receiver<(String, Made)>,
    frame: u64,
    /// counts finished pictures: what was laid out before one arrived is out of date
    pub loaded: u64,
    /// what color each is on the whole
    tones: HashMap<String, Color32>,
    dir: PathBuf,
}

/// Longest side a picture is kept at (bigger ones are shrunk when decoded).
const MAX_SIDE: u32 = 1400;

impl Images {
    pub fn new(ctx: &egui::Context) -> Images {
        let (tx, rx) = channel();
        let dir = crate::config::cache_dir().join("img");
        let _ = std::fs::create_dir_all(&dir);
        Images { ctx: ctx.clone(), pool: Pool::new(4), map: HashMap::new(), reels: HashMap::new(), tried: HashMap::new(), tx, rx, frame: 0, loaded: 0, tones: HashMap::new(), dir }
    }

    /// Takes in finished decodes and frees textures not drawn for a while. Once per frame.
    pub fn tick(&mut self) {
        self.frame += 1;
        while let Ok((key, img)) = self.rx.try_recv() {
            match img {
                Ok((img, reel)) => {
                    self.tried.remove(&key);
                    self.tones.insert(key.clone(), tone(&img));
                    self.reels.remove(&key);
                    self.reels.extend(reel.map(|r| (key.clone(), r)));
                    let e = Entry::Ready(self.ctx.load_texture(&key, img, TextureOptions::LINEAR), self.frame);
                    self.map.insert(key, e);
                }
                Err(later) => self.failed(&key, later),
            }
            self.loaded += 1;
        }
        if self.frame % 120 == 0 {
            let f = self.frame;
            self.map.retain(|_, e| !matches!(e, Entry::Ready(_, last) if f - *last > 1200));
            self.reels.retain(|k, _| self.map.contains_key(k));
        }
    }

    /// The texture and its size in points, or None while it loads (the load starts here).
    pub fn get(&mut self, key: &str) -> Option<(TextureHandle, Vec2)> {
        match self.map.get_mut(key) {
            Some(Entry::Ready(t, last)) => {
                *last = self.frame;
                let s = t.size_vec2();
                return Some((t.clone(), s));
            }
            Some(e) if !e.again() => return None,
            _ => {}
        }
        if key.starts_with("http") {
            self.fetch(key);
        } else if let Some(rest) = key.strip_prefix("data:") {
            if let Some((_, data)) = rest.split_once(";base64,") {
                let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim().replace(['\n', '\r', ' '], "")).unwrap_or_default();
                self.provide(key, bytes);
            } else {
                self.failed(key, false);
            }
        }
        None
    }

    /// A picture is on screen: if it's one that moves, it goes on.
    pub fn play(&mut self, key: &str) {
        let (Some(r), Some(Entry::Ready(t, _))) = (self.reels.get_mut(key), self.map.get_mut(key)) else { return };
        if !r.play(&self.ctx, t) {
            self.reels.remove(key);
        }
    }

    /// One that's drawn here, kept as long as it's shown.
    pub fn made(&mut self, key: &str, draw: impl FnOnce() -> ColorImage) -> TextureHandle {
        if let Some((t, _)) = self.get(key) {
            return t;
        }
        let t = self.ctx.load_texture(key, draw(), TextureOptions::LINEAR);
        self.map.insert(key.to_string(), Entry::Ready(t.clone(), self.frame));
        t
    }

    /// What color a picture is on the whole, for what's written on it.
    pub fn tone(&self, key: &str) -> Option<Color32> {
        self.tones.get(key).copied()
    }

    /// It was tried, and there's nothing to show.
    pub fn lost(&self, key: &str) -> bool {
        matches!(self.map.get(key), Some(Entry::Failed(..)))
    }

    /// Pictures still on their way.
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.map.values().filter(|e| matches!(e, Entry::Loading)).count()
    }

    /// How many go on moving.
    #[cfg(test)]
    pub fn moving(&self) -> usize {
        self.reels.len()
    }

    pub fn known(&self, key: &str) -> bool {
        self.map.get(key).is_some_and(|e| !e.again())
    }

    /// It can't be had (`later`: not now).
    pub fn failed(&mut self, key: &str, later: bool) {
        let n = self.tried.entry(key.to_string()).or_default();
        *n = if later { n.saturating_add(1).min(NEVER - 1) } else { NEVER };
        self.map.insert(key.to_string(), Entry::Failed(Instant::now(), *n));
    }

    /// There's a connection again: what failed for lack of one is tried when it's next shown.
    pub fn online(&mut self) {
        let before = self.map.len();
        self.map.retain(|_, e| !matches!(e, Entry::Failed(_, n) if *n != NEVER));
        if self.map.len() < before {
            self.tried.retain(|_, n| *n == NEVER);
            self.loaded += 1;
        }
    }

    /// Decodes bytes we got some other way (attachments shown inline).
    pub fn provide(&mut self, key: &str, bytes: Vec<u8>) {
        self.map.insert(key.to_string(), Entry::Loading);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let key = key.to_string();
        self.pool.push(move || {
            let _ = tx.send((key, unpacked(bytes, MAX_SIDE).ok_or(false)));
            ctx.request_repaint();
        });
    }

    /// Marks a key as loading (the app fetches the bytes and calls `provide`).
    pub fn pending(&mut self, key: &str) {
        if !matches!(self.map.get(key), Some(Entry::Ready(..))) {
            self.map.insert(key.to_string(), Entry::Loading);
        }
    }

    fn fetch(&mut self, url: &str) {
        // (no test asks anyone but the stand-in on this PC: a picture can tell a mail's sender
        // that it was looked at)
        if cfg!(test) && !url.starts_with("http://127.0.0.1") {
            return self.failed(url, false);
        }
        self.map.insert(url.to_string(), Entry::Loading);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let url = url.to_string();
        let path = self.dir.join(format!("{:016x}", hash(&url)));
        self.pool.push(move || {
            let load = || {
                let mut r = crate::auth::agent().get(&url).header("Accept", "image/webp,image/png,image/jpeg,image/*").call().map_err(|_| true)?;
                if !r.status().is_success() {
                    // (what isn't there won't be there later)
                    return Err(r.status().is_server_error() || matches!(r.status().as_u16(), 408 | 429));
                }
                let b = r.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|_| true)?;
                let img = decode(&b, MAX_SIDE).ok_or(false)?;
                let _ = std::fs::write(&path, &b);
                Ok((img, Reel::of(Arc::new(b), MAX_SIDE)))
            };
            let here = std::fs::read(&path).ok().and_then(|b| unpacked(b, MAX_SIDE));
            let img = here.map_or_else(load, Ok);
            let _ = tx.send((url, img));
            ctx.request_repaint();
        });
    }
}

fn tone(img: &ColorImage) -> Color32 {
    let all = img.as_raw();
    let step = 4 * (all.len() / 4 / 2000).max(1);
    let mut sum = [0u32; 4];
    let mut n = 0;
    for px in all.chunks_exact(4).step_by(step / 4) {
        sum.iter_mut().zip(px).for_each(|(s, v)| *s += *v as u32);
        n += 1;
    }
    let [r, g, b, a] = sum.map(|s| (s / n.max(1)) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

pub fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A picture from its file, and its frames if it moves.
fn unpacked(bytes: Vec<u8>, side: u32) -> Option<(ColorImage, Option<Reel>)> {
    Some((decode(&bytes, side)?, Reel::of(Arc::new(bytes), side)))
}

/// A picture from its file, with no side longer than `side`.
pub fn decode(bytes: &[u8], side: u32) -> Option<ColorImage> {
    use image::{DynamicImage, ImageDecoder, ImageReader};
    let mut d = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    // (phones save photos the way their camera is built in, and write down how to turn them)
    let turn = d.orientation().ok();
    let mut img = shrunk(DynamicImage::from_decoder(d).ok()?, side);
    if let Some(o) = turn {
        img.apply_orientation(o);
    }
    Some(colors(img))
}

pub fn shrunk(img: image::DynamicImage, side: u32) -> image::DynamicImage {
    if img.width() > side || img.height() > side { img.thumbnail(side, side) } else { img }
}

pub fn colors(img: image::DynamicImage) -> ColorImage {
    let rgba = img.into_rgba8();
    ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
}

/// Deletes cached pictures older than two weeks (called once at start, off the UI thread).
pub fn prune_cache() {
    std::thread::spawn(|| {
        let dir = crate::config::cache_dir().join("img");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let limit = std::time::SystemTime::now() - std::time::Duration::from_secs(14 * 24 * 3600);
        for e in rd.flatten() {
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < limit) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photos_are_the_right_way_up() {
        // red on the left, blue on the right, as the camera saw it
        let img = image::RgbImage::from_fn(64, 32, |x, _| image::Rgb(if x < 32 { [250, 0, 0] } else { [0, 0, 250] }));
        let mut jpg = std::io::Cursor::new(vec![]);
        img.write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
        let jpg = jpg.into_inner();
        let flat = decode(&jpg, 1000).unwrap();
        assert_eq!(flat.size(), [64, 32]);
        // "turn it to the right by 90°" (Exif, orientation 6)
        let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let turned = [&jpg[..2], exif, &jpg[2..]].concat();
        let up = decode(&turned, 1000).unwrap();
        assert_eq!(up.size(), [32, 64]);
        let (top, bottom) = (up.pixels()[10 * 32 + 16], up.pixels()[54 * 32 + 16]);
        assert!(top.r() > 200 && top.b() < 60 && bottom.b() > 200 && bottom.r() < 60, "{top:?} {bottom:?}");
        assert_eq!(decode(&turned, 16).unwrap().size(), [8, 16]);
        assert!(decode(b"no picture", 100).is_none());
    }

    #[test]
    fn failures_are_tried_again() {
        let ctx = egui::Context::default();
        let mut i = Images::new(&ctx);
        i.pending("att:a");
        assert!(i.known("att:a"));
        i.failed("att:a", true);
        assert!(i.known("att:a") && i.get("att:a").is_none(), "not right away");
        let ago = |i: &mut Images, s: u64| {
            if let Some(Entry::Failed(at, _)) = i.map.get_mut("att:a") {
                *at = Instant::now().checked_sub(std::time::Duration::from_secs(s)).unwrap();
            }
        };
        ago(&mut i, 16);
        assert!(!i.known("att:a"));
        i.pending("att:a");
        assert!(i.known("att:a"), "it's on its way again");
        i.failed("att:a", true);
        ago(&mut i, 16);
        assert!(i.known("att:a"), "later each time");
        ago(&mut i, 61);
        assert!(!i.known("att:a"));
        i.failed("att:a", true);
        i.failed("att:b", false);
        i.online();
        assert!(!i.known("att:a") && i.known("att:b"), "there's a connection again; what's no picture stays none");
    }
}
