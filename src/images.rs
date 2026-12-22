//! Pictures in mail and profile pictures: fetched by a few worker threads (newest request
//! first), cached on disk, decoded and shrunk off the UI thread. Textures that haven't been
//! drawn for a while are freed, so memory stays flat.

use base64::Engine;
use egui::{ColorImage, TextureHandle, TextureOptions, Vec2};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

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
    Failed,
}

pub struct Images {
    ctx: egui::Context,
    pool: Pool,
    map: HashMap<String, Entry>,
    tx: Sender<(String, Option<ColorImage>)>,
    rx: Receiver<(String, Option<ColorImage>)>,
    frame: u64,
    /// counts finished pictures: what was laid out before one arrived is out of date
    pub loaded: u64,
    dir: PathBuf,
}

/// Longest side a picture is kept at (bigger ones are shrunk when decoded).
const MAX_SIDE: u32 = 1400;

impl Images {
    pub fn new(ctx: &egui::Context) -> Images {
        let (tx, rx) = channel();
        let dir = crate::config::cache_dir().join("img");
        let _ = std::fs::create_dir_all(&dir);
        Images { ctx: ctx.clone(), pool: Pool::new(4), map: HashMap::new(), tx, rx, frame: 0, loaded: 0, dir }
    }

    /// Takes in finished decodes and frees textures not drawn for a while. Once per frame.
    pub fn tick(&mut self) {
        self.frame += 1;
        while let Ok((key, img)) = self.rx.try_recv() {
            let e = match img {
                Some(img) => Entry::Ready(self.ctx.load_texture(&key, img, TextureOptions::LINEAR), self.frame),
                None => Entry::Failed,
            };
            self.map.insert(key, e);
            self.loaded += 1;
        }
        if self.frame % 120 == 0 {
            let f = self.frame;
            self.map.retain(|_, e| !matches!(e, Entry::Ready(_, last) if f - *last > 1200));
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
            Some(_) => return None,
            None => {}
        }
        if key.starts_with("http") {
            self.fetch(key);
        } else if let Some(rest) = key.strip_prefix("data:") {
            if let Some((_, data)) = rest.split_once(";base64,") {
                let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim().replace(['\n', '\r', ' '], "")).unwrap_or_default();
                self.provide(key, bytes);
            } else {
                self.map.insert(key.to_string(), Entry::Failed);
            }
        }
        None
    }

    /// Pictures still on their way.
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.map.values().filter(|e| matches!(e, Entry::Loading)).count()
    }

    pub fn known(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    /// Decodes bytes we got some other way (attachments shown inline).
    pub fn provide(&mut self, key: &str, bytes: Vec<u8>) {
        self.map.insert(key.to_string(), Entry::Loading);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let key = key.to_string();
        self.pool.push(move || {
            let img = decode(&bytes);
            let _ = tx.send((key, img));
            ctx.request_repaint();
        });
    }

    /// Marks a key as loading (the app fetches the bytes and calls `provide`).
    pub fn pending(&mut self, key: &str) {
        self.map.entry(key.to_string()).or_insert(Entry::Loading);
    }

    fn fetch(&mut self, url: &str) {
        self.map.insert(url.to_string(), Entry::Loading);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let url = url.to_string();
        let path = self.dir.join(format!("{:016x}", hash(&url)));
        self.pool.push(move || {
            let bytes = std::fs::read(&path).ok().or_else(|| {
                let mut r = crate::auth::agent().get(&url).header("Accept", "image/webp,image/png,image/jpeg,image/*").call().ok()?;
                if !r.status().is_success() {
                    return None;
                }
                let b = r.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().ok()?;
                let _ = std::fs::write(&path, &b);
                Some(b)
            });
            let img = bytes.and_then(|b| decode(&b));
            let _ = tx.send((url, img));
            ctx.request_repaint();
        });
    }
}

pub fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > MAX_SIDE || img.height() > MAX_SIDE { img.thumbnail(MAX_SIDE, MAX_SIDE) } else { img };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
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
