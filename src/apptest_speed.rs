//! How long a frame takes, by hand and in a release build:
//! `build.ps1 "test how_fast -- --ignored --nocapture"` with `--release` (a debug build is several
//! times slower). `GM_MAILS=<folder>`: also with these mails, which are only named by number.

use crate::apptest::{Desk, desk, mails};
use egui::{Event, Key, Modifiers, Pos2, pos2, vec2};
use std::time::Duration;

/// Milliseconds of these frames: the middle one, one in twenty takes longer than the second, the
/// slowest.
fn say(what: &str, mut ui: Vec<Duration>, mut draw: Vec<Duration>) {
    let ms = |v: &mut Vec<Duration>| {
        v.sort();
        let at = |k: f64| v.get(((v.len() as f64 - 1.0) * k) as usize).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
        format!("{:6.2} {:6.2} {:6.2}", at(0.5), at(0.95), at(1.0))
    };
    println!("{what:<46} ui {}   drawing {}", ms(&mut ui), ms(&mut draw));
}

impl Desk {
    /// These frames one after the other, each with one of these events.
    fn frames(&mut self, what: &str, n: usize, each: impl Fn(usize) -> Vec<Event>) {
        let (mut ui, mut draw) = (vec![], vec![]);
        for k in 0..n {
            self.w.frame(each(k));
            ui.push(self.w.took);
            draw.push(self.w.draw_time());
        }
        say(what, ui, draw);
    }
}

fn typed(k: usize) -> Vec<Event> {
    vec![Event::Text(if k % 6 == 5 { " ".into() } else { ((b'a' + (k * 7 % 26) as u8) as char).to_string() })]
}

fn wheel(dy: f32) -> Event {
    Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE }
}

fn moved(p: Pos2) -> Event {
    Event::PointerMoved(p)
}

/// A gradient behind everything against one color, in a big window. They take turns, and it's the
/// quickest frames that count: whatever else the PC does then doesn't change the answer.
#[test]
#[ignore]
fn how_fast_are_gradients() {
    use crate::config::ThemePref;
    println!("milliseconds a frame: one in ten is quicker than the first, half are quicker than the second");
    for theme in [ThemePref::Dark, ThemePref::Light] {
        let mut desks = ["default", "afterglow"].map(|colors| {
            let mut d = desk(&format!("speed{colors}"), |s| mails(s, 60), |s| (s.theme, s.colors) = (theme, colors.into()));
            d.w.resize(2560.0, 1377.0);
            d.w.run(1.0);
            (colors, d, vec![[vec![], vec![]]; 3])
        });
        for _ in 0..12 {
            for (_, d, took) in &mut desks {
                for (what, took) in took.iter_mut().enumerate() {
                    for k in 0..20 {
                        d.w.frame(match what {
                            0 => vec![],
                            1 => vec![moved(pos2(700.0, 130.0 + k as f32 * 30.0))],
                            _ => vec![wheel(if k < 10 { -60.0 } else { 60.0 })],
                        });
                        took[0].push(d.w.took);
                        took[1].push(d.w.draw_time());
                    }
                }
            }
        }
        for (colors, _, took) in &mut desks {
            for (what, took) in ["the list, nothing moves", "the mouse goes over the rows", "the list scrolls"].iter().zip(took) {
                let [ui, draw] = took.each_mut().map(|v| {
                    v.sort();
                    format!("{:6.2} {:6.2}", v[v.len() / 10].as_secs_f64() * 1000.0, v[v.len() / 2].as_secs_f64() * 1000.0)
                });
                println!("{colors:<10} {what:<30} ui {ui}   drawing {draw}");
            }
        }
    }
}

#[test]
#[ignore]
fn how_fast() {
    let line = "<div>This is a line of the mail that is answered, with <b>some</b> bold words and a <a href='https://example.com/page'>link</a> in it.</div>";
    let mut d = desk(
        "speed",
        |s| {
            mails(s, 60);
            s.page("Ron <ron@x.com>", "Short one", "<div dir=ltr>Shall we meet at <b>eight</b>?</div>", &["INBOX"], 0);
            s.page("Ron <ron@x.com>", "Long one", &format!("<div dir=ltr>{}</div>", line.repeat(330)), &["INBOX"], 0);
            let first = s.mail_from("Ron <ron@x.com>", "Talk", "one", None, &["INBOX"], 90);
            for k in 0..40 {
                s.mail_from("Noa <noa@x.com>", "Re: Talk", &"Some words that are written here, again and again. ".repeat(8), Some(&first.thread), &["INBOX"], 80 - k);
            }
        },
        |s| s.undo_send = 0,
    );
    println!("milliseconds a frame: the middle one, 95 of 100, the slowest");
    d.frames("the list, nothing moves", 60, |_| vec![]);
    d.frames("the mouse goes over the rows", 120, |k| vec![moved(pos2(700.0, 130.0 + k as f32 * 5.0))]);
    d.frames("the list scrolls", 120, |k| vec![wheel(if k < 60 { -30.0 } else { 30.0 })]);
    d.w.press('c');
    d.w.run(1.0);
    d.w.write("ron@x.com");
    d.w.key("Tab");
    d.w.key("Tab");
    d.frames("a new message is written", 200, typed);
    d.w.key("Escape");
    d.w.run(1.2);
    for (subject, name) in [("Short one", "short"), ("Long one", "long")] {
        d.w.click(pos2(600.0, 32.0));
        d.w.key("ctrl+A");
        d.w.write(subject);
        d.w.key("Enter");
        d.calm();
        d.w.run(1.0);
        // (under the filters of a search)
        d.w.click(pos2(390.0, 188.0));
        d.calm();
        d.w.run(1.0);
        d.frames(&format!("a {name} mail scrolls"), 120, |k| vec![moved(pos2(800.0, 500.0)), wheel(if k < 60 { -60.0 } else { 60.0 })]);
        d.w.press('r');
        d.w.run(1.0);
        d.frames(&format!("an answer to a {name} mail is written"), 120, typed);
        d.w.key("ctrl+A");
        d.w.key("ctrl+Home");
        println!("   ({} characters with the mail that's answered)", d.compose().body.chars().count());
        d.frames("... with the mail in the text", 120, typed);
        d.w.key("ctrl+End");
        d.w.run(0.5);
        d.frames("... at its end", 120, typed);
        d.frames("... the cursor goes up", 60, |_| vec![Event::Key { key: Key::ArrowUp, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        d.w.key("Escape");
        d.w.run(1.2);
        d.w.click(pos2(284.0, 90.0));
        d.calm();
    }
    d.w.click(pos2(600.0, 32.0));
    d.w.key("ctrl+A");
    d.w.write("Talk");
    d.w.key("Enter");
    d.calm();
    d.w.run(1.0);
    d.w.click(pos2(390.0, 188.0));
    d.calm();
    d.w.run(1.0);
    d.w.write(";");
    d.w.run(1.0);
    d.frames("41 messages, all unfolded, scroll", 200, |k| vec![moved(pos2(800.0, 500.0)), wheel(if k < 100 { -150.0 } else { 150.0 })]);

    let Ok(dir) = std::env::var("GM_MAILS") else { return };
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
    files.sort();
    for (n, f) in files.iter().enumerate() {
        let html = String::from_utf8_lossy(&std::fs::read(f).unwrap()).into_owned();
        let mut d = desk("speedmail", |s| drop(s.page("Shop <shop@x.com>", "Mail", &html, &["INBOX"], 5)), |_| {});
        d.w.click(pos2(390.0, 138.0));
        let mut first = Duration::ZERO;
        let end = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < end && !d.app().bodies.keys().any(|k| !k.is_empty()) {
            d.w.frame(vec![]);
            first = first.max(d.w.took);
        }
        d.w.run(0.6);
        d.frames(&format!("mail {n:3}, {:4} KB, opened in {:4.0} ms", html.len() / 1024, first.as_secs_f64() * 1000.0), 60, |k| vec![moved(pos2(800.0, 500.0)), wheel(if k < 30 { -200.0 } else { 200.0 })]);
    }
}
