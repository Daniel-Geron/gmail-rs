//! The fonts a mail asks for by name. As in a browser that can be any font of this PC, in all its
//! weights. A font's files are only opened when the first text in it is drawn.

use egui::FontFamily;
use egui::epaint::text::{Blob, FontData, FontInsert, FontProvider, VariationCoords};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// The ones mail commonly names, and those of the composer's menu. Others follow them in the
/// order mail asks for them. A font is known by its place in this list.
const COMMON: [&str; 15] = ["arial", "times new roman", "georgia", "verdana", "tahoma", "trebuchet ms", "calibri", "arial black", "arial narrow", "comic sans ms", "garamond", "consolas", "segoe ui", "courier new", "roboto"];
pub const ARIAL: u8 = 0;
/// What browsers on Windows show when a mail names no font that's there, …
pub const TIMES: u8 = 1;
/// … for "monospace", …
pub const MONO: u8 = 11;
/// … and for "system-ui".
const SEGOE: u8 = 12;
/// Gmail's page has this one, so mails can use it there, and lots of Google's own do.
static ROBOTO: &[u8] = include_bytes!("../assets/Roboto.ttf");

#[derive(Clone)]
enum File {
    /// and which one, in a file with several
    At(PathBuf, u32),
    /// one that comes with the app, and has all weights in one file
    Own(&'static [u8], u16),
}

struct Face {
    weight: u16,
    italic: bool,
    file: File,
}

/// A file with letters, ready to be read.
struct Letters {
    name: String,
    blob: Blob,
    index: u32,
    weight: Option<u16>,
}

type Faces = Arc<Vec<Face>>;

/// Every font of this PC by its name ("arial bold italic"): its file, and which one in it.
fn installed() -> &'static HashMap<String, (PathBuf, u32)> {
    static ALL: OnceLock<HashMap<String, (PathBuf, u32)>> = OnceLock::new();
    ALL.get_or_init(|| {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW};
        let dir = crate::theme::fonts_dir();
        let path: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts\0".encode_utf16().collect();
        let mut all = HashMap::new();
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            let mut key = std::ptr::null_mut();
            // SAFETY: plain calls with buffers that live as long as they're used
            unsafe {
                if RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
                    continue;
                }
                for i in 0.. {
                    let (mut name, mut value) = ([0u16; 512], [0u16; 1024]);
                    let (mut n, mut v, mut kind) = (name.len() as u32, std::mem::size_of_val(&value) as u32, 0);
                    if RegEnumValueW(key, i, name.as_mut_ptr(), &mut n, std::ptr::null(), &mut kind, value.as_mut_ptr().cast(), &mut v) != 0 {
                        break;
                    }
                    if kind != REG_SZ {
                        continue;
                    }
                    let name = String::from_utf16_lossy(&name[..n as usize]).to_lowercase();
                    let file = String::from_utf16_lossy(&value[..v as usize / 2]).trim_end_matches('\0').to_string();
                    if ![".ttf", ".ttc", ".otf"].iter().any(|e| file.to_lowercase().ends_with(e)) {
                        continue;
                    }
                    // "Cambria & Cambria Math (TrueType)" = "cambria.ttc"
                    let name = name.rsplit_once(" (").map_or(name.as_str(), |(a, _)| a);
                    for (i, name) in name.split(" & ").enumerate() {
                        all.entry(name.trim().to_string()).or_insert((dir.join(&file), i as u32));
                    }
                }
                RegCloseKey(key);
            }
        }
        all
    })
}

const WEIGHTS: [(&str, u16); 12] = [(" thin", 100), (" extralight", 200), (" light", 300), (" semilight", 350), ("", 400), (" medium", 500), (" semibold", 600), (" demibold", 600), (" bold", 700), (" extrabold", 800), (" black", 900), (" heavy", 900)];

/// The faces of a font. None that's upright: it isn't on this PC.
fn faces(name: &str) -> Vec<Face> {
    if name == "roboto" {
        return [400, 500, 700].map(|weight| Face { weight, italic: false, file: File::Own(ROBOTO, weight) }).into();
    }
    let all = installed();
    let mut out: Vec<Face> = vec![];
    let mut add = |name: String, weight: u16, italic: bool| {
        if let Some((file, index)) = all.get(&name) {
            out.push(Face { weight, italic, file: File::At(file.clone(), *index) });
        }
    };
    for (kind, weight) in WEIGHTS {
        add(format!("{name}{kind}"), weight, false);
        add(format!("{name}{kind} italic"), weight, true);
    }
    // "Segoe UI Light" in bold ("Arial Black" is that already)
    if let Some(all) = WEIGHTS.iter().filter(|w| !w.0.is_empty() && w.1 < 600).find_map(|w| name.strip_suffix(w.0)) {
        add(format!("{all} bold"), 700, false);
    }
    out
}

struct Known {
    names: HashMap<String, Option<u8>>,
    list: Vec<Faces>,
}

fn known() -> std::sync::MutexGuard<'static, Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN
        .get_or_init(|| {
            let list: Vec<Faces> = COMMON.iter().map(|n| Arc::new(faces(n))).collect();
            let names = COMMON.iter().zip(&list).enumerate().map(|(i, (n, f))| (n.to_string(), (!f.is_empty()).then_some(i as u8))).collect();
            Mutex::new(Known { names, list })
        })
        .lock()
        .unwrap()
}

/// The font with this name (in small letters), if it's on this PC.
pub fn find(name: &str) -> Option<u8> {
    let mut k = known();
    if let Some(i) = k.names.get(name) {
        return *i;
    }
    let f = faces(name);
    let i = (f.iter().any(|f| !f.italic) && k.list.len() < u8::MAX as usize).then(|| {
        k.list.push(Arc::new(f));
        (k.list.len() - 1) as u8
    });
    k.names.insert(name.to_string(), i);
    i
}

/// The first font of a CSS list that's there. None is the app's own, which Gmail's page has too.
pub fn first(list: &str) -> Option<u8> {
    for f in list.to_lowercase().split(',') {
        let name = match f.trim().trim_matches(['"', '\'']).trim() {
            "helvetica" | "sans-serif" => "arial",
            "times" | "serif" => "times new roman",
            "system-ui" | "ui-sans-serif" => return Some(SEGOE),
            "courier" => "courier new",
            "monospace" | "ui-monospace" => return Some(MONO),
            "cursive" => "comic sans ms",
            "google sans" | "google sans text" => return None,
            f => f,
        };
        if let Some(i) = find(name) {
            return Some(i);
        }
    }
    Some(TIMES)
}

/// Its name.
pub fn name(i: u8) -> Option<String> {
    known().names.iter().find(|n| *n.1 == Some(i)).map(|n| n.0.clone())
}

/// How big its capitals are when they stand for small letters, next to usual ones. (Fonts that
/// have letters of their own for that have wider ones.)
pub fn small(family: &FontFamily) -> f32 {
    use skrifa::raw::TableProvider;
    let own = |d: &FontData| {
        let f = skrifa::FontRef::from_index((*d.font).as_ref(), d.index).ok()?;
        let list = f.gsub().ok()?.feature_list().ok()?;
        Some(list.feature_records().iter().any(|r| r.feature_tag() == skrifa::Tag::new(b"smcp")))
    };
    if datas(family).first().and_then(own) == Some(true) { 0.84 } else { 0.7 }
}

/// Whether the italic files of the usual fonts have these letters.
pub fn latin(text: &str) -> bool {
    text.chars().all(|c| matches!(c as u32, 0..0x590 | 0x1e00..0x2600 | 0xfb00..0xfb1d))
}

/// How far a weight is from the one that's asked for, in the order CSS tries them.
fn far(has: u16, want: u16) -> (u8, u16) {
    let step = match want {
        _ if has == want => 0,
        400..=500 if has > want && has <= 500 => 1,
        400..=500 => 2 + u8::from(has > want),
        _ => 1 + u8::from((has > want) == (want < 400)),
    };
    (step, has.abs_diff(want))
}

/// A font for this text, and whether its letters have to be slanted: where there's no italic
/// file, or no such letters in it.
pub fn face(i: u8, weight: u16, italic: bool, text: &str) -> (FontFamily, bool) {
    // (Arial Black is Arial's heaviest weight to Windows)
    let i = if i == ARIAL && weight > 700 && find("arial black").is_some() { 7 } else { i };
    let faces = known().list.get(i as usize).cloned().unwrap_or_default();
    let best = |italic: bool| faces.iter().enumerate().filter(|(_, f)| f.italic == italic).min_by_key(|(_, f)| far(f.weight, weight)).map(|(k, _)| k);
    let leaning = (italic && latin(text)).then(|| best(true)).flatten();
    let k = leaning.or_else(|| best(false)).unwrap_or(0);
    // what the font hasn't got comes from Arial in the same weight
    let arial = u8::from(weight >= 600) + 2 * u8::from(leaning.is_some());
    (FontFamily::Name(format!("mail {i} {k} {arial}").into()), italic && leaning.is_none())
}

/// Goes up when egui starts its picture of all letters over, because it's full: what was laid
/// out before then would show whatever is in their places now. (The app asks in every pass.)
pub fn atlas(ctx: &egui::Context) -> u32 {
    let full = ctx.fonts(|f| f.font_atlas_fill_ratio());
    ctx.data_mut(|d| {
        let (last, n) = d.get_temp_mut_or_default::<(f32, u32)>(egui::Id::new("letters"));
        *n += u32::from(full < *last);
        *last = full;
        *n
    })
}

/// The files of a [`face`], the first one first.
fn files(family: &FontFamily) -> Option<Vec<Letters>> {
    let FontFamily::Name(n) = family else { return None };
    let mut n = n.strip_prefix("mail ")?.split(' ').filter_map(|n| n.parse::<usize>().ok());
    let (i, k, arial) = (n.next()?, n.next()?, n.next()?);
    let mut out: Vec<Letters> = vec![];
    let mut add = |f: Option<&Face>| {
        let Some(f) = f else { return };
        let l = match &f.file {
            File::At(path, index) => open(path).map(|blob| Letters { name: format!("{}#{index}", path.display()), blob, index: *index, weight: None }),
            File::Own(data, w) => Some(Letters { name: format!("own#{w}"), blob: FontData::from_static(data).font, index: 0, weight: Some(*w) }),
        };
        out.extend(l.filter(|l| out.iter().all(|o| o.name != l.name)));
    };
    let list = known().list.clone();
    add(list.get(i).and_then(|f| f.get(k)));
    let (weight, italic) = (if arial % 2 == 1 { 700 } else { 400 }, arial >= 2);
    for lean in [italic, false] {
        add(list[ARIAL as usize].iter().find(|f| f.weight == weight && f.italic == lean));
    }
    Some(out)
}

/// A font file, opened once.
fn open(path: &std::path::Path) -> Option<Blob> {
    static OPEN: Mutex<Option<HashMap<PathBuf, Option<Blob>>>> = Mutex::new(None);
    let mut open = OPEN.lock().unwrap();
    open.get_or_insert_default().entry(path.to_path_buf()).or_insert_with(|| crate::theme::map_file(path).map(|b| FontData::from_static(b).font)).clone()
}

/// The families that aren't mail's, in the order they're asked for a letter.
type Chain = Vec<(String, Arc<FontData>)>;
static CHAINS: OnceLock<HashMap<FontFamily, Chain>> = OnceLock::new();

/// Tells egui about the fonts of Windows. `own`: the app's families, set up already.
pub fn setup(ctx: &egui::Context, own: impl FnOnce() -> HashMap<FontFamily, Chain>) {
    CHAINS.get_or_init(own);
    ctx.set_font_providers(vec![Arc::new(Windows)]);
}

struct Windows;

impl FontProvider for Windows {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        let Some(files) = files(family) else { return vec![] };
        let bold = matches!(family, FontFamily::Name(n) if n.ends_with(['1', '3']));
        let rest = CHAINS.get().and_then(|c| c.get(&if bold { FontFamily::Name("bold".into()) } else { FontFamily::Proportional }));
        let mine = files.into_iter().map(|l| {
            let mut data = FontData { font: l.blob, index: l.index, tweak: Default::default() };
            if let Some(w) = l.weight {
                data.tweak.coords = VariationCoords::new([(b"wght", w as f32)]);
            }
            FontInsert { name: l.name, data, families: vec![] }
        });
        mine.chain(rest.into_iter().flatten().map(|(n, d)| FontInsert { name: n.clone(), data: (**d).clone(), families: vec![] })).collect()
    }
}

/// The files of any family, the first one first.
fn blobs(family: &FontFamily) -> Vec<(Blob, u32)> {
    datas(family).into_iter().map(|d| (d.font, d.index)).collect()
}

fn datas(family: &FontFamily) -> Vec<FontData> {
    match CHAINS.get().and_then(|m| m.get(family)) {
        Some(own) => own.iter().map(|(_, d)| (**d).clone()).collect(),
        None => Windows.fonts_for_family(family).into_iter().map(|f| f.data).collect(),
    }
}

/// How far a font reaches above and below the line its letters stand on, the gap it wants between
/// lines, and how high its "x" is, all for letters of size 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub up: f32,
    pub down: f32,
    pub gap: f32,
    pub x: f32,
}

impl Metrics {
    /// Above and below the line, for letters of this size: whole pixels, as in browsers.
    pub fn reach(self, size: f32) -> (f32, f32) {
        ((self.up * size).round(), (self.down * size).round())
    }
    /// `line-height: normal`
    pub fn normal(self, size: f32) -> f32 {
        let (up, down) = self.reach(size);
        up + down + (self.gap * size).round()
    }
}

/// Browsers on Windows ask DirectWrite for these, which goes by the font's Windows numbers.
pub fn metrics(family: &FontFamily) -> Metrics {
    use skrifa::raw::TableProvider;
    thread_local! {
        static SEEN: std::cell::RefCell<HashMap<FontFamily, Metrics>> = Default::default();
    }
    let look = || {
        let (b, i) = blobs(family).into_iter().next()?;
        let f = skrifa::FontRef::from_index((*b).as_ref(), i).ok()?;
        let em = f.head().ok()?.units_per_em() as f32;
        let (os2, hhea) = (f.os2().ok()?, f.hhea().ok()?);
        let (up, down, gap) = if os2.fs_selection().bits() & 0x80 != 0 {
            (os2.s_typo_ascender() as f32, -os2.s_typo_descender() as f32, os2.s_typo_line_gap() as f32)
        } else {
            let (a, d) = (os2.us_win_ascent() as f32, os2.us_win_descent() as f32);
            (a, d, hhea.line_gap().to_i16() as f32 - (a + d - (hhea.ascender().to_i16() - hhea.descender().to_i16()) as f32))
        };
        Some(Metrics { up: up / em, down: down / em, gap: gap.max(0.0) / em, x: os2.sx_height().map_or(0.5, |x| x as f32 / em) })
    };
    SEEN.with(|s| *s.borrow_mut().entry(family.clone()).or_insert_with(|| look().unwrap_or(Metrics { up: 0.9, down: 0.22, gap: 0.0, x: 0.5 })))
}

/// Which of its files a family takes a letter from: egui draws letters of different files as
/// pieces of their own, but doesn't say which those are.
pub fn file_of(family: &FontFamily, c: char) -> u8 {
    use skrifa::MetadataProvider;
    #[derive(Default)]
    struct Seen {
        files: Vec<(Blob, u32)>,
        letters: HashMap<char, u8>,
    }
    thread_local! {
        static SEEN: std::cell::RefCell<HashMap<FontFamily, Seen>> = Default::default();
    }
    // (marks that say which way to read and the like can't be seen)
    if matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}') {
        return 0;
    }
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        let seen = s.entry(family.clone()).or_insert_with(|| Seen { files: blobs(family), letters: HashMap::new() });
        let files = &seen.files;
        *seen.letters.entry(c).or_insert_with(|| {
            let has = |(b, i): &(Blob, u32)| skrifa::FontRef::from_index((**b).as_ref(), *i).is_ok_and(|f| f.charmap().map(c).is_some_and(|g| g != skrifa::GlyphId::NOTDEF));
            files.iter().position(has).unwrap_or(0) as u8
        })
    })
}

/// The parts of a letter's outline that go below the line it stands on, as straight pieces: for a
/// letter of size 1, down is positive.
type Below = Arc<Vec<[(f32, f32); 2]>>;

fn below(family: &FontFamily, c: char) -> Below {
    use skrifa::MetadataProvider;
    use skrifa::outline::{DrawSettings, OutlinePen};
    #[derive(Default)]
    struct Pen {
        out: Vec<[(f32, f32); 2]>,
        first: (f32, f32),
        at: (f32, f32),
    }
    impl Pen {
        fn go(&mut self, x: f32, y: f32) {
            let to = (x, -y);
            if self.at.1.max(to.1) > 0.01 {
                self.out.push([self.at, to]);
            }
            self.at = to;
        }
    }
    impl OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            (self.first, self.at) = ((x, -y), (x, -y));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.go(x, y);
        }
        fn quad_to(&mut self, bx: f32, by: f32, x: f32, y: f32) {
            let (ax, ay) = (self.at.0, -self.at.1);
            for t in [0.25, 0.5, 0.75, 1.0] {
                let s: f32 = 1.0 - t;
                self.go(s * s * ax + 2.0 * s * t * bx + t * t * x, s * s * ay + 2.0 * s * t * by + t * t * y);
            }
        }
        fn curve_to(&mut self, bx: f32, by: f32, cx: f32, cy: f32, x: f32, y: f32) {
            let (ax, ay) = (self.at.0, -self.at.1);
            for t in [0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0] {
                let s: f32 = 1.0 - t;
                let of = |a: f32, b: f32, c: f32, d: f32| s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d;
                self.go(of(ax, bx, cx, x), of(ay, by, cy, y));
            }
        }
        fn close(&mut self) {
            let (x, y) = self.first;
            self.go(x, -y);
        }
    }
    let data = datas(family);
    let draw = || {
        let d = data.get(file_of(family, c) as usize)?;
        let f = skrifa::FontRef::from_index((*d.font).as_ref(), d.index).ok()?;
        let at = f.axes().location(d.tweak.coords.as_ref().iter().map(|(tag, v)| (skrifa::Tag::new(&tag.to_be_bytes()), *v)));
        let mut pen = Pen::default();
        let size = skrifa::instance::Size::new(1.0);
        f.outline_glyphs().get(f.charmap().map(c)?)?.draw(DrawSettings::unhinted(size, &at), &mut pen).ok()?;
        Some(pen.out)
    };
    Arc::new(draw().unwrap_or_default())
}

/// Where letters like this cross a band below the line they stand on, for size 1: from where to
/// where, from the letter's left end.
pub fn crosses(family: &FontFamily, c: char, from: f32, to: f32) -> Option<(f32, f32)> {
    thread_local! {
        static SEEN: std::cell::RefCell<HashMap<FontFamily, HashMap<char, Below>>> = Default::default();
    }
    if c == ' ' {
        return None;
    }
    let b = SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if !s.contains_key(family) {
            s.insert(family.clone(), HashMap::new());
        }
        s.get_mut(family).unwrap().entry(c).or_insert_with(|| below(family, c)).clone()
    });
    let mut hit: Option<(f32, f32)> = None;
    for [p, q] in b.iter() {
        let (p, q) = if p.1 <= q.1 { (p, q) } else { (q, p) };
        let (a, z) = (from.max(p.1), to.min(q.1));
        if a > z {
            continue;
        }
        let x = |y: f32| if q.1 > p.1 { p.0 + (q.0 - p.0) * (y - p.1) / (q.1 - p.1) } else { p.0 };
        for x in if q.1 > p.1 { [x(a), x(z)] } else { [p.0, q.0] } {
            hit = Some(hit.map_or((x, x), |(l, r)| (l.min(x), r.max(x))));
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines under words leave room for the letters that go below them.
    #[test]
    fn below_the_line() {
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let arial = face(ARIAL, 400, false, "a").0;
        let at = |c| crosses(&arial, c, 0.1, 0.12);
        for c in "abcdefhiklmnorstuvwxzABCXYZ0123456789.:-אבגדהוזחטילמנסעפצרשת ".chars() {
            assert_eq!(at(c), None, "{c}");
        }
        for c in "gjpqy,;()קךןףץ".chars() {
            let (l, r) = at(c).unwrap_or_else(|| panic!("{c}"));
            assert!(l < r && l > -0.1 && r < 0.75, "{c} {l} {r}");
        }
        // the leg of a "p" is at its left, that of a "q" at its right
        assert!(at('p').unwrap().1 < 0.2 && at('q').unwrap().0 > 0.35);
        // (nothing goes down that far)
        assert_eq!(crosses(&arial, 'p', 0.5, 0.6), None);
    }

    #[test]
    fn by_name_and_weight() {
        assert_eq!((first("Helvetica Neue, helvetica, sans-serif"), first("'Google Sans',Roboto"), first("no such font"), first("Foo, monospace")), (Some(ARIAL), None, Some(TIMES), Some(MONO)));
        let file = |i: u8, w: u16, it: bool, t: &str| files(&face(i, w, it, t).0).unwrap()[0].name.to_lowercase();
        let ends = |i: u8, w: u16, it: bool, t: &str, f: &str| assert!(file(i, w, it, t).ends_with(f), "{} is not {f}", file(i, w, it, t));
        ends(ARIAL, 400, false, "a", "arial.ttf#0");
        ends(ARIAL, 500, false, "a", "arial.ttf#0");
        ends(ARIAL, 600, false, "a", "arialbd.ttf#0");
        ends(ARIAL, 900, false, "a", "ariblk.ttf#0");
        ends(ARIAL, 700, true, "a", "arialbi.ttf#0");
        // there's no Hebrew in Arial's italic: the upright one is slanted
        ends(ARIAL, 700, true, "שלום", "arialbd.ttf#0");
        assert!(face(ARIAL, 700, true, "שלום").1 && !face(ARIAL, 700, true, "a").1);
        for (w, f) in [(100, "segoeuil.ttf#0"), (300, "segoeuil.ttf#0"), (350, "segoeuisl.ttf#0"), (500, "segoeui.ttf#0"), (600, "seguisb.ttf#0"), (700, "segoeuib.ttf#0"), (800, "seguibl.ttf#0")] {
            ends(SEGOE, w, false, "a", f);
        }
        // the one that comes with the app, in all its weights
        let roboto = first("Foo, Roboto, Arial").unwrap();
        for (w, f) in [(300, "own#400"), (400, "own#400"), (500, "own#500"), (600, "own#700"), (900, "own#700")] {
            ends(roboto, w, false, "a", f);
        }
        assert!(face(roboto, 400, true, "a").1);
        // any font of the PC, also one that shares its file
        let cambria = find("cambria").unwrap();
        ends(cambria, 400, false, "a", "cambria.ttc#0");
        assert_eq!(find("cambria"), Some(cambria));
        assert!(find("open sans that is not there").is_none());
        // the ones Windows didn't get letters for: Arial has them, and then the app's own fonts
        crate::theme::setup_fonts(&egui::Context::default());
        let f = face(find("georgia").unwrap(), 400, false, "a").0;
        assert_eq!(files(&f).unwrap().len(), 2);
        assert_eq!((file_of(&f, 'a'), file_of(&f, 'ש')), (0, 1));
        assert!(file_of(&f, '漢') > 1);
        // signs that take the place of letters: Outlook's smiley is a "J"
        let w = face(find("wingdings").unwrap(), 400, false, "J").0;
        assert_eq!((file_of(&w, 'J'), file_of(&w, '§')), (0, 0));
    }

    /// `line-height: normal`, measured in Chromium with letters of these sizes.
    #[test]
    fn as_high_as_in_a_browser() {
        let mut wrong = vec![];
        for (name, heights) in [
            ("arial", [15, 16, 18, 23, 34]),
            ("times new roman", [16, 16, 18, 23, 34]),
            ("georgia", [15, 16, 19, 22, 35]),
            ("verdana", [16, 17, 19, 24, 36]),
            ("tahoma", [16, 17, 19, 24, 36]),
            ("trebuchet ms", [15, 16, 19, 23, 35]),
            ("calibri", [15, 17, 19, 24, 37]),
            ("arial black", [18, 19, 23, 28, 42]),
            ("arial narrow", [15, 16, 18, 22, 34]),
            ("comic sans ms", [18, 19, 23, 28, 42]),
            ("garamond", [14, 16, 18, 22, 34]),
            ("consolas", [15, 17, 19, 23, 36]),
            ("segoe ui", [17, 19, 21, 27, 40]),
            ("courier new", [15, 16, 18, 23, 34]),
            ("david", [13, 13, 16, 20, 29]),
            ("gisha", [15, 16, 19, 24, 35]),
            ("cambria", [15, 16, 19, 23, 36]),
        ] {
            let Some(i) = find(name) else { continue };
            let m = metrics(&face(i, 400, false, "a").0);
            let got = [13.0, 14.0, 16.0, 20.0, 30.0f32].map(|s| m.normal(s) as i32);
            if got != heights {
                wrong.push(format!("{name}: {got:?}, not {heights:?} ({m:?})"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
