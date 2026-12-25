//! Mails laid out for tests: where every word, picture and box of them is.

use crate::layout::{Item, Laid, View};
use crate::place::Lay;
use egui::{FontFamily, Rect};

/// A word, from the left to the right and from the top of its font to the bottom.
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub x: (f32, f32),
    pub y: (f32, f32),
    /// the line it stands on
    pub base: f32,
}

pub struct Sheet {
    pub laid: Laid,
    pub words: Vec<Word>,
}

/// A mail for a page `w` wide, with all its pictures there: `pics` are their addresses and sizes.
pub fn sheet_with(html: &str, w: f32, pics: &[(&str, [usize; 2])]) -> Sheet {
    let ctx = egui::Context::default();
    crate::theme::setup_fonts(&ctx);
    let doc = crate::html::parse(html);
    let blocks = crate::render::Compiler::new(&doc.css, None).compile(&doc.root);
    let mut images = crate::images::Images::new(&ctx);
    for (src, size) in pics {
        let _ = images.made(src, || egui::ColorImage::filled(*size, egui::Color32::BLUE));
    }
    let mut out = None;
    let mut full = ctx.run_ui(Default::default(), |ui| {
        let p = ui.painter().clone();
        let mut v = View::plain(&mut images);
        let laid = Lay::run(p.clone(), &mut v, &blocks, false, &mut Default::default(), w);
        let mut words = vec![];
        for t in laid.lines() {
            // the line its letters stand on, as they're really drawn
            let Some(base) = t.jobs.iter().find_map(|(pos, job)| {
                let g = p.layout_job(job.clone());
                let r = g.rows.first()?;
                let raise = t.spans.iter().find(|s| (s.x.0 - pos.x).abs() < 0.02 && s.x.1 > s.x.0)?.look.raise;
                Some(pos.y + r.pos.y + r.row.glyphs.first()?.pos.y + raise)
            }) else {
                continue;
            };
            let chars: Vec<char> = t.text.chars().collect();
            let mut k = 0;
            while k < chars.len() {
                if chars[k] == ' ' || crate::lines::unseen(chars[k]) {
                    k += 1;
                    continue;
                }
                // (every element's part of a word is one of its own)
                let item = |k: usize| t.spans.iter().find(|s| s.letters.contains(&k)).map(|s| std::sync::Arc::as_ptr(&s.look));
                let end = (k..chars.len()).find(|e| chars[*e] == ' ' || chars[*e] == '\u{fffc}' || item(*e) != item(k)).unwrap_or(chars.len());
                let at = t.marks(&(t.start + k..t.start + end));
                let look = &t.spans.iter().find(|s| s.letters.contains(&k)).unwrap().look;
                let text: String = chars[k..end].iter().collect();
                let family = look.family.map_or(FontFamily::Proportional, |i| crate::fonts::face(i, look.weight, look.italic, &text).0);
                let (up, down) = crate::fonts::metrics(&family).reach(look.size);
                let base = base - look.raise;
                words.push(Word { text, x: (at.iter().map(|r| r.left()).fold(f32::MAX, f32::min), at.iter().map(|r| r.right()).fold(f32::MIN, f32::max)), y: (base - up, base + down), base });
                k = end;
            }
        }
        out = Some(Sheet { laid, words });
    });
    full.textures_delta.clear();
    out.unwrap()
}

pub fn sheet(html: &str, w: f32) -> Sheet {
    sheet_with(html, w, &[])
}

impl Sheet {
    pub fn word(&self, text: &str) -> &Word {
        self.words.iter().find(|w| w.text == text).unwrap_or_else(|| panic!("no {text:?} in {:?}", self.words.iter().map(|w| &w.text).collect::<Vec<_>>()))
    }

    pub fn pics(&self) -> Vec<Rect> {
        self.laid.items.iter().filter_map(|i| if let Item::Image { rect, .. } = i { Some(*rect) } else { None }).collect()
    }

    /// What has a color behind it: boxes, cells, words.
    pub fn boxes(&self) -> Vec<(Rect, egui::Color32)> {
        let words = self.laid.lines().flat_map(|t| t.under.iter().copied());
        self.laid.items.iter().filter_map(|i| if let Item::Fill { rect, color: Some(c), .. } = i { Some((*rect, *c)) } else { None }).chain(words).collect()
    }
}

/// The mails in mailtest.txt: names, HTML, and what a browser makes of them. `GM_ONLY=<part of a
/// name>` leaves out the others.
fn cases(drawn: bool) -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let only = std::env::var("GM_ONLY").unwrap_or_default();
    let all = include_str!("mailtest.txt").split("\n## ").skip(1).map(|case| {
        let (name, rest) = case.split_once('\n').unwrap();
        let (html, want) = rest.rsplit_once("\n= ").unwrap();
        (name, html, want.trim_end().split(" | ").collect())
    });
    all.filter(|c| c.0.starts_with("drawn") == drawn && c.0.contains(&only)).collect()
}

/// What positions don't show: frames, round corners, gradients, lines under words. The pixels that
/// are noted, which are near the edges of all that, have the color they have in a browser (or one
/// next to them has).
#[test]
fn drawn_like_in_a_browser() {
    // (each quarter in a color of its own)
    let picture = |w: u32, h: u32| {
        let of = |x: u32, y: u32| [[220, 40, 40], [40, 160, 60], [40, 70, 200], [240, 200, 40]][(2 * (2 * y / h) + 2 * x / w) as usize];
        let mut out = std::io::Cursor::new(vec![]);
        image::RgbImage::from_fn(w, h, |x, y| image::Rgb(of(x, y))).write_to(&mut out, image::ImageFormat::Png).unwrap();
        format!("data:image/png;base64,{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, out.into_inner()))
    };
    let (quad, large) = (picture(40, 20), picture(400, 200));
    let mut wrong = vec![];
    for (name, html, want) in cases(true) {
        let im = crate::shots::draw(&html.replace("https://x.com/quad.png", &quad).replace("https://x.com/large.png", &large), false, 900.0, false, true);
        for w in want {
            let (at, c) = w.split_once('#').unwrap();
            let at: Vec<i64> = at.split_whitespace().map(|n| n.parse().unwrap()).collect();
            let c = u32::from_str_radix(c, 16).unwrap().to_be_bytes();
            let get = |x: i64, y: i64| im.get_pixel_checked(x as u32, y as u32).map_or([255; 3], |p| p.0);
            let near = |x: i64, y: i64| get(at[0] + x, at[1] + y).iter().zip(&c[1..]).all(|(a, b)| a.abs_diff(*b) <= 20);
            if !(-1..=1).any(|x| (-1..=1).any(|y| near(x, y))) {
                let p = get(at[0], at[1]);
                wrong.push(format!("{name}: {w} is #{:02x}{:02x}{:02x}", p[0], p[1], p[2]));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The mails in mailtest.txt look as they do in a browser: every word, picture and colored box is
/// within a pixel of where that has it.
#[test]
fn like_in_a_browser() {
    let mut wrong = vec![];
    for (name, html, want) in cases(false) {
        let s = sheet_with(html, 900.0, &[("https://x.com/big.png", [600, 200]), ("https://x.com/small.png", [40, 20])]);
        let place = |r: &Rect| vec![r.left(), r.top(), r.width(), r.height()];
        let mut words: Vec<&Word> = s.words.iter().filter(|w| w.y.1 - w.y.0 > 1.5).collect();
        let mut pics: Vec<_> = s.pics().iter().filter(|r| r.width() > 2.0 && r.height() > 2.0).map(place).collect();
        let mut boxes: Vec<_> = s.boxes().iter().filter(|b| b.0.width() > 0.5 && b.0.height() > 0.5).map(|(r, c)| (format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()), place(r))).collect();
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.05);
        for w in want {
            let mut n: Vec<&str> = w.split(' ').collect();
            let what = n.remove(0);
            let at: Vec<f32> = n.iter().map(|n| n.parse().unwrap()).collect();
            let found = if what == "[]" {
                match pics.iter().position(|p| near(p, &at)) {
                    Some(i) => {
                        pics.remove(i);
                        continue;
                    }
                    None => format!("{pics:.1?}"),
                }
            } else if what.len() == 7 && what.starts_with('#') {
                match boxes.iter().position(|(c, p)| c == what && near(p, &at)) {
                    Some(i) => {
                        boxes.remove(i);
                        continue;
                    }
                    None => format!("{:.1?}", boxes.iter().filter(|b| b.0 == what).map(|b| &b.1).collect::<Vec<_>>()),
                }
            } else {
                let what = what.to_lowercase();
                let here = |w: &Word| near(&[w.x.0, w.y.0], &at);
                let same = |w: &Word| what == w.text.to_lowercase();
                let part = |w: &Word| what.starts_with(&w.text.to_lowercase());
                let best = words.iter().position(|w| here(w) && same(w)).or(words.iter().position(|w| here(w) && part(w)));
                match best.or(words.iter().position(|w| same(w))) {
                    Some(i) => {
                        let w = words.remove(i);
                        // (a word that's broken is one to the browser)
                        let mut whole = w.text.to_lowercase();
                        while whole != what && words.get(i).is_some_and(|n| what[whole.len()..].starts_with(&n.text.to_lowercase())) {
                            whole += &words.remove(i).text.to_lowercase();
                        }
                        if here(w) {
                            continue;
                        }
                        format!("{:.1} {:.1}", w.x.0, w.y.0)
                    }
                    None => "nowhere".into(),
                }
            };
            wrong.push(format!("{name}: {w} is {found}"));
        }
        wrong.extend(words.iter().map(|w| format!("{name}: only here: {w:.1?}")));
        wrong.extend(pics.iter().map(|w| format!("{name}: only here: [] {w:.1?}")));
        wrong.extend(boxes.iter().map(|w| format!("{name}: only here: {w:.1?}")));
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Something in itself, over and over.
fn nested(kind: &str, n: usize) -> String {
    let (a, b) = match kind {
        "div" => ("<div style='padding-left:1px'>", "</div>"),
        "plain" => ("<div>", "</div>"),
        "quote" => ("<div class='gmail_quote'>On Sunday Dana wrote:<br><blockquote class='gmail_quote' style='margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex'><div dir='ltr'>", "</div></blockquote></div>"),
        "table" => ("<table><tr><td>", "</td></tr></table>"),
        "span" => ("<span style='color:#123456'>", "</span>"),
        "list" => ("<ul><li>", "</li></ul>"),
        "inline" => ("<div style='display:inline-block'>", "</div>"),
        "flex" => ("<div style='display:flex'>", "</div>"),
        "float" => ("<div style='float:left'>", "</div>"),
        "high" => ("<table width='100%' height='100%'><tr><td height='100%' valign='middle'>", "</td></tr></table>"),
        "tall" => ("<div style='height:100%;min-height:50%;max-height:90%;overflow:hidden'>", "</div>"),
        "fixed" => ("<table width='100%' style='table-layout:fixed;border-collapse:collapse;border:1px solid red'><tr><td width='50%' style='padding:0'>", "</td><td>x</td></tr></table>"),
        "spans" => ("<table border=1><tr><td rowspan=2>a</td><td colspan=2 valign=baseline>", "</td></tr><tr><td>b</td><td>c</td></tr></table>"),
        "grid" => ("<div style='display:grid;grid-template-columns:1fr 2fr'><div>a</div><div>", "</div></div>"),
        "column" => ("<div style='display:flex;flex-direction:column'><div>a</div><div style='flex:1'>", "</div></div>"),
        "parts" => ("<div style='display:flex'><div>a</div><div style='flex:1'>", "</div></div>"),
        "words" => ("a <span style='display:inline-block;padding:1px'>b ", "</span> c"),
        "tables" => ("a <span style='display:inline-table'>b ", "</span> c"),
        "margins" => ("<div style='margin:10px 0'><p>a</p>", "<p>b</p></div>"),
        "bold" => ("<b>", "</b>"),
        "link" => ("<a href='https://example.com/a'><div>", "</div></a>"),
        "open" => ("<div>", ""),
        k => panic!("{k}"),
    };
    format!("<p>Before</p>{}The middle{}<p>After</p>", a.repeat(n), b.repeat(n))
}

/// How deep things can be in each other before there's no stack left: `GM_DEEP=<kind>:<how often>`,
/// `GM_STACK=<megabytes>`.
#[test]
#[ignore]
fn how_deep() {
    let Ok(what) = std::env::var("GM_DEEP") else { return };
    let mb: usize = std::env::var("GM_STACK").map_or(1, |s| s.parse().unwrap());
    let (kind, n) = what.split_once(':').unwrap();
    let html = nested(kind, n.parse().unwrap());
    let t = std::time::Instant::now();
    let s = std::thread::Builder::new().stack_size(mb << 20).spawn(move || sheet(&html, 900.0).words.len()).unwrap().join().unwrap();
    println!("{what} in {mb} MB: {s} words, {:.0?}", t.elapsed());
}

/// For comparing with a browser: the places of all words and pictures of the mails in `GM_MAILS`
/// go to `<name>.app.json` (`GM_WIDTH`, `GM_ONLY=<part of a name>`; pictures are 600 by 200).
#[test]
#[ignore]
fn measure_mails() {
    let Ok(dir) = std::env::var("GM_MAILS") else { return };
    let w = std::env::var("GM_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(900.0);
    let only = std::env::var("GM_ONLY").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html") && only.split(',').any(|o| p.to_string_lossy().contains(o))).collect();
    files.sort();
    let files = std::sync::Mutex::new(files);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                loop {
                    let Some(p) = files.lock().unwrap().pop() else { break };
                    let html = std::fs::read_to_string(&p).unwrap();
                    let srcs: std::collections::BTreeSet<&str> = html.split(['"', '\'', '(', ')', ' ', '>']).filter(|s| s.starts_with("data:image")).collect();
                    let pics: Vec<_> = srcs.into_iter().map(|s| (s, [600, 200])).collect();
                    let s = sheet_with(&html, w, &pics);
                    let mut out: Vec<serde_json::Value> = s.words.iter().map(|w| serde_json::json!(["w", w.text, w.x.0, w.x.1, w.y.0, w.y.1])).collect();
                    out.extend(s.pics().iter().filter(|r| r.width() > 2.0 && r.height() > 2.0).map(|r| serde_json::json!(["i", "", r.left(), r.right(), r.top(), r.bottom()])));
                    out.extend(s.boxes().iter().map(|(r, c)| {
                        let [r8, g, b, a] = c.to_srgba_unmultiplied();
                        let a = if a == 255 { String::new() } else { format!("/{}", a as f32 / 255.0) };
                        serde_json::json!(["b", format!("#{r8:02x}{g:02x}{b:02x}{a}"), r.left(), r.right(), r.top(), r.bottom()])
                    }));
                    std::fs::write(p.with_extension("app.json"), serde_json::to_string(&out).unwrap()).unwrap();
                }
            });
        }
    });
}
