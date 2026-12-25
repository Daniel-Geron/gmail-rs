//! Pictures that move: animated GIFs and WebPs. Only the frames that come next are unpacked, by
//! a thread of its own that waits until they're shown, so one takes hardly more room than a
//! picture that stands still. And only what's on screen goes on.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, Frames, ImageDecoder};
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

/// One with more pixels than this stands still.
const BIGGEST: u64 = 4_000_000;

/// A frame, and how many seconds it stays.
type Next = (ColorImage, f64);

pub struct Reel {
    bytes: Arc<Vec<u8>>,
    /// no side of it is shown longer than this
    side: u32,
    /// its frames, once it was seen, and whether somebody waits for one
    running: Option<(Receiver<Next>, Arc<AtomicBool>)>,
    /// when the next one is due (app time)
    due: f64,
    /// how many were shown
    pub shown: usize,
}

struct Shared(Arc<Vec<u8>>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Reel {
    /// The picture's frames, if it has more than one.
    pub fn of(bytes: Arc<Vec<u8>>, side: u32) -> Option<Reel> {
        moves(&bytes).then(|| Reel { bytes, side, running: None, due: 0.0, shown: 0 })
    }

    /// It's on screen: puts the frame there that's due. Returns false when it's over (the last
    /// frame stays).
    pub fn play(&mut self, ctx: &Context, tex: &mut TextureHandle) -> bool {
        let now = ctx.input(|i| i.time);
        if self.running.is_none() {
            let (tx, rx) = sync_channel(1);
            let waits = Arc::new(AtomicBool::new(false));
            let (bytes, side, w, ctx) = (self.bytes.clone(), self.side, waits.clone(), ctx.clone());
            std::thread::spawn(move || unpack(bytes, side, &tx, &w, &ctx));
            (self.running, self.due) = (Some((rx, waits)), now);
        }
        let Some((frames, waits)) = &self.running else { return false };
        if now >= self.due {
            let next = match frames.try_recv() {
                // (it says so when there's one; and there may be one since)
                Err(TryRecvError::Empty) => {
                    waits.store(true, SeqCst);
                    frames.try_recv()
                }
                other => other,
            };
            match next {
                Ok((img, stays)) => {
                    tex.set(img, TextureOptions::LINEAR);
                    // (one that nobody saw for a while doesn't hurry to catch up)
                    self.due = if now - self.due > 0.25 { now } else { self.due } + stays;
                    self.shown += 1;
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        ctx.request_repaint_after_secs((self.due - now).max(0.0) as f32);
        true
    }
}

fn frames(bytes: &Arc<Vec<u8>>) -> Option<Frames<'static>> {
    let r = Cursor::new(Shared(bytes.clone()));
    let small = |(w, h): (u32, u32)| w as u64 * h as u64 <= BIGGEST;
    if bytes.starts_with(b"GIF8") {
        GifDecoder::new(r).ok().filter(|d| small(d.dimensions())).map(|d| d.into_frames())
    } else if bytes.get(8..12) == Some(b"WEBP") {
        WebPDecoder::new(r).ok().filter(|d| d.has_animation() && small(d.dimensions())).map(|d| d.into_frames())
    } else {
        None
    }
}

fn moves(bytes: &Arc<Vec<u8>>) -> bool {
    frames(bytes).is_some_and(|f| f.take(2).filter(|f| f.is_ok()).count() == 2)
}

/// How often it's shown in all (None: again and again).
fn times(bytes: &[u8]) -> Option<u32> {
    let after = |what: &[u8], skip: usize| {
        let at = bytes.windows(what.len()).position(|w| w == what)? + what.len() + skip;
        Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)
    };
    if bytes.starts_with(b"GIF8") {
        // (without this block it doesn't start over at all)
        match after(b"NETSCAPE2.0\x03\x01", 0) {
            Some(0) => None,
            Some(n) => Some(n + 1),
            None => Some(1),
        }
    } else {
        // (its size and the background's color are before it)
        after(b"ANIM", 8).filter(|n| *n > 0)
    }
}

/// Frame after frame, until nobody wants any more.
fn unpack(bytes: Arc<Vec<u8>>, side: u32, to: &SyncSender<Next>, waits: &AtomicBool, ctx: &Context) {
    let mut left = times(&bytes);
    loop {
        for f in frames(&bytes).into_iter().flatten() {
            let Ok(f) = f else { return };
            let (n, d) = f.delay().numer_denom_ms();
            let ms = n as f64 / d.max(1) as f64;
            // (as browsers have it: one without a time isn't meant to race)
            let stays = if ms <= 10.0 { 0.1 } else { ms / 1000.0 };
            let img = crate::images::colors(crate::images::shrunk(f.into_buffer().into(), side));
            if to.send((img, stays)).is_err() {
                return;
            }
            if waits.swap(false, SeqCst) {
                ctx.request_repaint();
            }
        }
        match &mut left {
            Some(1) => return,
            Some(n) => *n -= 1,
            None => {}
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba, RgbaImage};

    /// Frames in these colors, each for so many ms.
    pub fn gif(size: (u32, u32), colors: &[([u8; 3], u32)], again: Option<Repeat>) -> Vec<u8> {
        let mut out = vec![];
        {
            let mut e = GifEncoder::new(&mut out);
            if let Some(r) = again {
                e.set_repeat(r).unwrap();
            }
            for ([r, g, b], ms) in colors {
                let img = RgbaImage::from_pixel(size.0, size.1, Rgba([*r, *g, *b, 255]));
                e.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(*ms, 1))).unwrap();
            }
        }
        out
    }

    const RGB: [([u8; 3], u32); 3] = [([250, 0, 0], 100), ([0, 250, 0], 200), ([0, 0, 250], 0)];

    #[test]
    fn which_ones_move() {
        let of = |b: Vec<u8>| Reel::of(Arc::new(b), 1000).is_some();
        assert!(of(gif((8, 8), &RGB, None)));
        assert!(!of(gif((8, 8), &RGB[..1], Some(Repeat::Infinite))), "a single frame");
        assert!(!of(gif((8, 8), &RGB, None)[..60].to_vec()), "cut off");
        assert!(!of(b"GIF89a".to_vec()) && !of(b"RIFF1234WEBP".to_vec()) && !of(vec![]));
    }

    #[test]
    fn how_often() {
        assert_eq!(times(&gif((8, 8), &RGB, None)), Some(1));
        assert_eq!(times(&gif((8, 8), &RGB, Some(Repeat::Infinite))), None);
        assert_eq!(times(&gif((8, 8), &RGB, Some(Repeat::Finite(2)))), Some(3));
        let webp = |n: u8| [&b"RIFF\0\0\0\0WEBPVP8X"[..], b"ANIM\x06\0\0\0\xff\xff\xff\xff", &[n, 0]].concat();
        assert_eq!((times(&webp(0)), times(&webp(4))), (None, Some(4)));
    }

    /// The frames come one after the other, and stop when it's over.
    #[test]
    fn frame_after_frame() {
        let all = |again| {
            let (tx, rx) = sync_channel(1);
            let bytes = Arc::new(gif((40, 20), &RGB, again));
            std::thread::spawn(move || unpack(bytes, 10, &tx, &AtomicBool::new(false), &Context::default()));
            rx.iter().take(20).map(|(img, stays)| (img.size(), img.pixels()[0], (stays * 1000.0).round() as i32)).collect::<Vec<_>>()
        };
        let once = all(None);
        assert_eq!(once.iter().map(|f| (f.0, f.2)).collect::<Vec<_>>(), [([10, 5], 100), ([10, 5], 200), ([10, 5], 100)]);
        for (f, want) in once.iter().zip(RGB) {
            let c = f.1;
            assert!([c.r(), c.g(), c.b()].iter().zip(want.0).all(|(a, b)| a.abs_diff(b) < 8), "{c:?} {want:?}");
        }
        assert_eq!(all(Some(Repeat::Finite(1))).len(), 6);
        assert_eq!(all(Some(Repeat::Infinite)).len(), 20);
    }
}
