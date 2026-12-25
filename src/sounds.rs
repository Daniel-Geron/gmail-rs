//! Notification sounds: Windows' own toast sounds, the .wav files that ship with Windows, a set
//! of small sounds synthesized here (no files to ship), and the user's own .wav.
//!
//! A sound is stored as a string id:
//! - `win:Mail`         Windows toast sound (the toast plays it, so Do Not Disturb applies)
//! - `synth:chime`      made by [`synth`] and played with PlaySound
//! - `media:Ring03`     `%WINDIR%\Media\Ring03.wav`
//! - `file:C:\x.wav`    any .wav the user picked
//! - `none`             silent

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const DEFAULT: &str = "win:Mail";
pub const NONE: &str = "none";

pub struct Choice {
    pub id: String,
    pub name: String,
}

pub struct Group {
    pub name: &'static str,
    pub items: Vec<Choice>,
}

const WIN: [(&str, &str); 5] = [("Mail", "Mail"), ("Default", "Default"), ("IM", "Instant message"), ("SMS", "Text message"), ("Reminder", "Reminder")];

const SYNTH: [(&str, &str); 22] = [
    ("chime", "Chime"),
    ("ding", "Ding"),
    ("doorbell", "Ding-dong"),
    ("bubble", "Bubble"),
    ("pop", "Pop"),
    ("droplet", "Droplet"),
    ("marimba", "Marimba"),
    ("kalimba", "Kalimba"),
    ("glass", "Glass"),
    ("twinkle", "Twinkle"),
    ("sparkle", "Sparkle"),
    ("pluck", "Pluck"),
    ("harp", "Harp"),
    ("rise", "Rise"),
    ("fall", "Fall"),
    ("blip", "Blip blip"),
    ("knock", "Knock knock"),
    ("woodblock", "Woodblock"),
    ("arcade", "Coin"),
    ("levelup", "Level up"),
    ("zen", "Zen bowl"),
    ("softbell", "Soft bell"),
];

const MEDIA: [(&str, &str); 23] = [
    ("Windows Notify Email", "Notify email"),
    ("Windows Notify Messaging", "Notify messaging"),
    ("Windows Notify Calendar", "Notify calendar"),
    ("Windows Notify System Generic", "Notify generic"),
    ("Windows Notify", "Notify"),
    ("Windows Proximity Notification", "Proximity"),
    ("Windows Message Nudge", "Nudge"),
    ("Windows Balloon", "Balloon"),
    ("Windows Ding", "Windows ding"),
    ("Windows Hardware Insert", "Device connect"),
    ("Windows Unlock", "Unlock"),
    ("Windows Exclamation", "Exclamation"),
    ("Windows Information Bar", "Information bar"),
    ("Windows Print complete", "Print complete"),
    ("Windows Feed Discovered", "Feed discovered"),
    ("Speech On", "Speech on"),
    ("Speech Sleep", "Speech sleep"),
    ("Windows Logon", "Logon"),
    ("chimes", "Chimes (classic)"),
    ("chord", "Chord (classic)"),
    ("ding", "Ding (classic)"),
    ("notify", "Notify (classic)"),
    ("tada", "Tada (classic)"),
];

fn media_path(name: &str) -> PathBuf {
    let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    win.join("Media").join(format!("{name}.wav"))
}

/// Everything to choose from, grouped as the menu shows it.
pub fn groups() -> &'static [Group] {
    static G: OnceLock<Vec<Group>> = OnceLock::new();
    G.get_or_init(build_groups)
}

fn build_groups() -> Vec<Group> {
    let mut media: Vec<Choice> = MEDIA.iter().filter(|(f, _)| media_path(f).exists()).map(|(f, n)| Choice { id: format!("media:{f}"), name: n.to_string() }).collect();
    for kind in ["Alarm", "Ring"] {
        for i in 1..=10 {
            let f = format!("{kind}{i:02}");
            if media_path(&f).exists() {
                media.push(Choice { id: format!("media:{f}"), name: format!("{kind} {i}") });
            }
        }
    }
    vec![
        Group { name: "Windows", items: WIN.iter().map(|(id, n)| Choice { id: format!("win:{id}"), name: n.to_string() }).collect() },
        Group { name: "gmail-rs", items: SYNTH.iter().map(|(id, n)| Choice { id: format!("synth:{id}"), name: n.to_string() }).collect() },
        Group { name: "Windows sound files", items: media },
    ]
}

/// What the menu shows for an id.
pub fn name(id: &str) -> String {
    if id == NONE {
        return "No sound".into();
    }
    if let Some(p) = id.strip_prefix("file:") {
        return PathBuf::from(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string());
    }
    if let Some(w) = id.strip_prefix("win:") {
        if let Some((_, n)) = WIN.iter().find(|(k, _)| *k == w) {
            return format!("Windows: {n}");
        }
    }
    if let Some(s) = id.strip_prefix("synth:") {
        if let Some((_, n)) = SYNTH.iter().find(|(k, _)| *k == s) {
            return n.to_string();
        }
    }
    if let Some(m) = id.strip_prefix("media:") {
        if let Some((_, n)) = MEDIA.iter().find(|(k, _)| *k == m) {
            return n.to_string();
        }
        for kind in ["Alarm", "Ring"] {
            if let Some(i) = m.strip_prefix(kind).and_then(|n| n.parse::<u32>().ok()) {
                return format!("{kind} {i}");
            }
        }
        return m.to_string();
    }
    id.to_string()
}

/// The `<audio>` element for a toast. Windows sounds are played by the toast itself; everything
/// else is played by [`play`] and the toast stays silent.
pub fn toast_audio(id: &str) -> String {
    match id.strip_prefix("win:") {
        Some(w) if WIN.iter().any(|(k, _)| *k == w) => format!(r#"<audio src="ms-winsoundevent:Notification.{w}"/>"#),
        _ => r#"<audio silent="true"/>"#.into(),
    }
}

/// True when [`play`] has to play it (the toast won't).
pub fn needs_play(id: &str) -> bool {
    id != NONE && !id.starts_with("win:")
}

/// Don't make noise during a presentation, a full-screen game or Windows' quiet hours.
pub fn quiet() -> bool {
    use windows_sys::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, SHQueryUserNotificationState};
    let mut st = 0;
    let ok = unsafe { SHQueryUserNotificationState(&mut st) } == 0;
    ok && st != QUNS_ACCEPTS_NOTIFICATIONS && st != QUNS_APP
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Play a sound now (async). Also used by the ▶ preview in Settings, so Windows sounds play too.
pub fn play(id: &str) {
    #[cfg(test)]
    crate::sys::LAUNCHED.lock().unwrap().push(format!("sound {id}"));
    if crate::sys::headless() {
        return;
    }
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_MEMORY, SND_NODEFAULT};
    unsafe {
        if let Some(w) = id.strip_prefix("win:") {
            let a = wide(&format!("Notification.{w}"));
            PlaySoundW(a.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC);
        } else if let Some(s) = id.strip_prefix("synth:") {
            if let Some(wav) = synth_wav(s) {
                PlaySoundW(wav.as_ptr() as *const u16, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
            }
        } else if let Some(m) = id.strip_prefix("media:") {
            let p = wide(&media_path(m).to_string_lossy());
            PlaySoundW(p.as_ptr(), std::ptr::null_mut(), SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
        } else if let Some(f) = id.strip_prefix("file:") {
            let p = wide(f);
            PlaySoundW(p.as_ptr(), std::ptr::null_mut(), SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

/// PlaySound with SND_ASYNC keeps reading the buffer after it returns, so the bytes live forever.
fn synth_wav(name: &str) -> Option<&'static [u8]> {
    static CACHE: OnceLock<Mutex<HashMap<String, &'static [u8]>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap();
    if let Some(w) = c.get(name) {
        return Some(w);
    }
    let samples = synth(name)?;
    let w: &'static [u8] = Box::leak(wav(&samples).into_boxed_slice());
    c.insert(name.to_string(), w);
    Some(w)
}

// ------------------------------------------------------------------ synthesizer

const SR: f32 = 44100.0;

#[derive(Clone, Copy)]
enum Inst {
    /// struck bell: near-harmonic partials, long decay
    Bell(f32),
    /// glass / crystal: inharmonic partials
    Glass,
    Marimba,
    Kalimba,
    /// Karplus-Strong string
    Pluck,
    /// soft sine with a quick fade
    Sine(f32),
    /// pitch sweep to the second frequency, over the given seconds
    Sweep(f32, f32),
    Wood,
    Square(f32),
}

fn note_freq(n: &str) -> f32 {
    // "C5", "F#6", "Bb4"
    let b = n.as_bytes();
    let base = match b[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        _ => 11,
    };
    let (acc, rest) = match b.get(1) {
        Some(b'#') => (1, &n[2..]),
        Some(b'b') => (-1, &n[2..]),
        _ => (0, &n[1..]),
    };
    let oct: i32 = rest.parse().unwrap_or(5);
    let midi = 12 * (oct + 1) + base + acc;
    440.0 * 2f32.powf((midi - 69) as f32 / 12.0)
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn partials(f: f32, parts: &[(f32, f32, f32)], len: f32) -> Vec<f32> {
    // (ratio, amplitude, decay seconds)
    let n = (len * SR) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let attack = (t / 0.003).min(1.0);
            let mut v = 0.0;
            for &(r, a, d) in parts {
                if f * r < SR / 2.0 {
                    v += a * (std::f32::consts::TAU * f * r * t).sin() * (-t / d).exp();
                }
            }
            v * attack
        })
        .collect()
}

fn render(inst: Inst, f: f32) -> Vec<f32> {
    use std::f32::consts::TAU;
    match inst {
        Inst::Bell(d) => partials(f, &[(1.0, 1.0, d), (2.0, 0.45, d * 0.6), (3.0, 0.22, d * 0.4), (4.07, 0.12, d * 0.3), (5.2, 0.06, d * 0.2)], d * 6.0),
        Inst::Glass => partials(f, &[(1.0, 1.0, 0.7), (2.76, 0.4, 0.35), (5.4, 0.2, 0.2), (8.93, 0.1, 0.12)], 2.5),
        Inst::Marimba => partials(f, &[(1.0, 1.0, 0.22), (3.93, 0.35, 0.06), (9.2, 0.12, 0.02)], 1.2),
        Inst::Kalimba => partials(f, &[(1.0, 1.0, 0.45), (5.9, 0.25, 0.05), (12.1, 0.08, 0.02)], 2.2),
        Inst::Wood => {
            let mut v = partials(f, &[(1.0, 1.0, 0.035), (2.72, 0.5, 0.02), (4.6, 0.25, 0.012)], 0.25);
            let mut r = Rng(0x9e3779b9);
            for (i, s) in v.iter_mut().take((0.006 * SR) as usize).enumerate() {
                let x = i as f32 / (0.006 * SR);
                *s += r.next() * 0.3 * (1.0 - x) * (x * 6.0).min(1.0);
            }
            v
        }
        Inst::Sine(d) => partials(f, &[(1.0, 1.0, d), (2.0, 0.08, d * 0.5)], d * 6.0),
        Inst::Square(len) => {
            let n = (len * SR) as usize;
            (0..n)
                .map(|i| {
                    let t = i as f32 / SR;
                    let env = (t / 0.002).min(1.0) * (1.0 - t / len).max(0.0).powf(0.6);
                    let ph = (f * t).fract();
                    // a little softer than a pure square
                    let sq = if ph < 0.5 { 1.0 } else { -1.0 };
                    0.35 * (sq * 0.7 + 0.3 * (TAU * f * t).sin()) * env
                })
                .collect()
        }
        Inst::Sweep(f1, d) => {
            let n = (d * 2.5 * SR) as usize;
            let k = (f1 / f).ln();
            (0..n)
                .map(|i| {
                    let t = i as f32 / SR;
                    let u = (t / d).min(1.0);
                    // phase of an exponential sweep, then holding at f1
                    let ph = if k.abs() < 1e-4 { f * t } else if t <= d { f * d / k * ((k * u).exp() - 1.0) } else { f * d / k * (k.exp() - 1.0) + f1 * (t - d) };
                    let env = (t / 0.002).min(1.0) * (-t / (d * 0.6)).exp();
                    (TAU * ph).sin() * env
                })
                .collect()
        }
        Inst::Pluck => {
            let p = (SR / f).round().max(2.0) as usize;
            let mut r = Rng(0x1234567);
            let mut buf: Vec<f32> = (0..p).map(|_| r.next()).collect();
            // a softer pick: smooth the noise and remove its offset
            for _ in 0..3 {
                let c = buf.clone();
                for i in 0..p {
                    buf[i] = (c[(i + p - 1) % p] + 2.0 * c[i] + c[(i + 1) % p]) / 4.0;
                }
            }
            let mean = buf.iter().sum::<f32>() / p as f32;
            buf.iter_mut().for_each(|v| *v -= mean);
            let n = (1.8 * SR) as usize;
            let mut out = Vec::with_capacity(n);
            let mut j = 0;
            for _ in 0..n {
                let a = buf[j];
                let b = buf[(j + 1) % p];
                buf[j] = 0.996 * 0.5 * (a + b);
                out.push(a * (out.len() as f32 / (0.002 * SR)).min(1.0));
                j = (j + 1) % p;
            }
            out
        }
    }
}

/// (start seconds, note, instrument, volume)
fn score(name: &str) -> Option<Vec<(f32, f32, Inst, f32)>> {
    let n = note_freq;
    let s = match name {
        "chime" => vec![(0.0, n("E6"), Inst::Bell(0.35), 1.0), (0.12, n("B6"), Inst::Bell(0.4), 0.8)],
        "ding" => vec![(0.0, n("A5"), Inst::Bell(0.4), 1.0)],
        "doorbell" => vec![(0.0, n("E5"), Inst::Bell(0.45), 1.0), (0.38, n("C5"), Inst::Bell(0.55), 1.0)],
        "bubble" => vec![(0.0, 380.0, Inst::Sweep(1100.0, 0.06), 1.0), (0.11, 520.0, Inst::Sweep(1500.0, 0.05), 0.8)],
        "pop" => vec![(0.0, 300.0, Inst::Sweep(900.0, 0.035), 1.0)],
        "droplet" => vec![(0.0, 1700.0, Inst::Sweep(650.0, 0.09), 1.0), (0.16, 1500.0, Inst::Sweep(600.0, 0.08), 0.35)],
        "marimba" => vec![(0.0, n("G5"), Inst::Marimba, 1.0), (0.09, n("C6"), Inst::Marimba, 1.0), (0.18, n("E6"), Inst::Marimba, 1.0)],
        "kalimba" => vec![(0.0, n("D6"), Inst::Kalimba, 1.0), (0.14, n("A5"), Inst::Kalimba, 0.8), (0.28, n("F#6"), Inst::Kalimba, 0.9)],
        "glass" => vec![(0.0, n("E6"), Inst::Glass, 1.0)],
        "twinkle" => vec![(0.0, n("C7"), Inst::Glass, 0.8), (0.1, n("G6"), Inst::Glass, 0.7), (0.2, n("E7"), Inst::Glass, 0.8)],
        "sparkle" => ["C6", "E6", "G6", "B6", "D7", "G7"].iter().enumerate().map(|(i, x)| (i as f32 * 0.055, n(x), Inst::Glass, 0.5 + i as f32 * 0.06)).collect(),
        "pluck" => vec![(0.0, n("E5"), Inst::Pluck, 1.0), (0.1, n("B5"), Inst::Pluck, 0.9)],
        "harp" => ["C5", "E5", "G5", "C6", "E6"].iter().enumerate().map(|(i, x)| (i as f32 * 0.06, n(x), Inst::Pluck, 0.8)).collect(),
        "rise" => ["C5", "E5", "G5", "C6"].iter().enumerate().map(|(i, x)| (i as f32 * 0.07, n(x), Inst::Sine(0.12), 0.9)).collect(),
        "fall" => ["C6", "G5", "E5", "C5"].iter().enumerate().map(|(i, x)| (i as f32 * 0.07, n(x), Inst::Sine(0.12), 0.9)).collect(),
        "blip" => vec![(0.0, n("E6"), Inst::Sine(0.05), 1.0), (0.12, n("E6"), Inst::Sine(0.05), 1.0)],
        "knock" => vec![(0.0, 420.0, Inst::Wood, 1.0), (0.16, 420.0, Inst::Wood, 0.9)],
        "woodblock" => vec![(0.0, 900.0, Inst::Wood, 1.0), (0.09, 1200.0, Inst::Wood, 0.8)],
        "arcade" => vec![(0.0, n("B5"), Inst::Square(0.07), 1.0), (0.07, n("E6"), Inst::Square(0.3), 1.0)],
        "levelup" => ["C5", "E5", "G5", "C6", "G5", "C6"].iter().enumerate().map(|(i, x)| (i as f32 * 0.06, n(x), Inst::Square(if i == 5 { 0.25 } else { 0.06 }), 0.8)).collect(),
        "zen" => vec![(0.0, n("G4"), Inst::Bell(0.65), 1.0), (0.0, n("D5"), Inst::Bell(0.5), 0.25)],
        "softbell" => vec![(0.0, n("C5"), Inst::Bell(0.6), 1.0), (0.0, n("G5"), Inst::Bell(0.5), 0.35)],
        _ => return None,
    };
    Some(s)
}

/// Mono samples for a synthesized sound, peak-normalized to a polite level.
pub fn synth(name: &str) -> Option<Vec<f32>> {
    let notes = score(name)?;
    let mut out: Vec<f32> = vec![];
    for (t, f, inst, vol) in notes {
        let v = render(inst, f);
        let at = (t * SR) as usize;
        if out.len() < at + v.len() {
            out.resize(at + v.len(), 0.0);
        }
        for (i, s) in v.into_iter().enumerate() {
            out[at + i] += s * vol;
        }
    }
    // trim the silent tail, then fade out the last bit
    let peak = out.iter().fold(0f32, |m, s| m.max(s.abs())).max(1e-6);
    let end = out.iter().rposition(|s| s.abs() > peak * 0.004).unwrap_or(0) + 1;
    out.truncate(end);
    let fade = ((0.03 * SR) as usize).min(out.len());
    let len = out.len();
    for i in 0..fade {
        out[len - fade + i] *= 1.0 - i as f32 / fade as f32;
    }
    for s in &mut out {
        *s *= 0.55 / peak;
    }
    Some(out)
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&(SR as u32).to_le_bytes());
    w.extend_from_slice(&(SR as u32 * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    w
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_synth_sound_renders() {
        for (id, _) in super::SYNTH {
            let s = super::synth(id).unwrap_or_else(|| panic!("{id} has no score"));
            assert!(s.len() > 1000 && s.len() < 44100 * 4, "{id}: {} samples", s.len());
            assert!(s.iter().all(|v| v.is_finite() && v.abs() <= 0.56), "{id} clips");
        }
    }

    /// `SOUND_DUMP=dir cargo test` writes every synthesized sound as a .wav to listen to.
    #[test]
    fn dump() {
        let Some(dir) = std::env::var_os("SOUND_DUMP") else { return };
        for (id, _) in super::SYNTH {
            std::fs::write(std::path::Path::new(&dir).join(format!("{id}.wav")), super::wav(&super::synth(id).unwrap())).unwrap();
        }
    }
}
