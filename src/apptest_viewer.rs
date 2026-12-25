//! The attachment viewer and printing, used like a person does (see apptest.rs).

use crate::apptest::{Desk, desk};
use crate::fake::State;
use crate::mail::Folder;
use crate::mime::{Outgoing, Part, parse_addresses};
use crate::theme::icon;
use egui::{Pos2, Vec2, pos2, vec2};
use std::path::PathBuf;

/// A mail as a file.
fn eml(from: &str, subject: &str, text: &str, files: Vec<Part>) -> Vec<u8> {
    let o = Outgoing {
        from: crate::mime::parse_address(from).unwrap(),
        to: parse_addresses("Ron <ron@x.com>, dana.viewer@gmail.com"),
        cc: vec![],
        bcc: vec![],
        subject: subject.into(),
        html: None,
        text: text.into(),
        in_reply_to: String::new(),
        references: String::new(),
        files,
        reaction: None,
        calendar: None,
    };
    [b"Date: Wed, 23 Dec 2026 10:00:00 +0200\r\n".to_vec(), crate::mime::build(&o)].concat()
}

/// A picture: black above, and below it as many gray lines as it has rows, so that its sizes and
/// places can be told apart.
fn picture(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| if y < h / 2 { image::Rgb([20, 90, 200]) } else { image::Rgb([(x * 255 / w) as u8, 160, 60]) });
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn pages(n: usize) -> Vec<u8> {
    let heads: Vec<String> = (1..=n).map(|i| format!("Chapter {i}")).collect();
    let all: Vec<Vec<&str>> = heads.iter().map(|h| vec![h.as_str(), "first line", "second line"]).collect();
    crate::pdf::sample(&all.iter().map(|p| p.as_slice()).collect::<Vec<_>>())
}

fn downloads() -> PathBuf {
    crate::config::test_folder("viewer")
}

fn box_of(fill: impl FnOnce(&mut State)) -> Desk {
    let mut d = desk("viewer", fill, |s| (s.ask_download, s.download_dir) = (false, downloads().to_string_lossy().into_owned()));
    d.go(Folder::Inbox);
    d
}

impl Desk {
    /// Clicks on a file's tile, above its name.
    pub(crate) fn tile(&mut self, name: &str) {
        // (under the mouse a tile has its name at the top, and buttons at the bottom)
        self.w.hover(pos2(640.0, 32.0));
        self.w.run(0.2);
        let p = self.w.at(name) - vec2(0.0, 60.0);
        self.w.click(p);
    }

    /// Opens a file of the open conversation, and waits until it's on the screen.
    pub(crate) fn view(&mut self, name: &str, see: &str) {
        self.tile(name);
        if !self.w.until(10.0, |a| a.preview.is_some()) {
            self.w.shot("missing");
            panic!("{name} doesn't open: {:?} {}", self.w.texts(), self.w.toast());
        }
        self.w.until_seen(20.0, see);
        self.w.run(0.5);
    }

    fn place(&self) -> (Vec2, Vec2) {
        self.app().viewed.place()
    }
}

#[test]
fn mails_in_mails_open() {
    let third = eml("Lior <lior@x.com>", "The third one", "Text of the third.", vec![]);
    let second = eml("נועה כהן <noa@x.com>", "תוכנית לשבוע הבא", "The inner text.\r\nVisit https://example.com/page now.", vec![Part::new("deep.eml", "message/rfc822", third), Part::new("inner.pdf", "application/pdf", pages(2)), Part::new("sheet.xlsx", "application/x", b"PK".to_vec())]);
    let mut d = box_of(|s| {
        s.mail_with("Ann <ann@x.com>", "Look at this", &[("message/rfc822", "first.eml", &second), ("image/png", "small.png", &picture(300, 200))], &["INBOX"], 10);
    });
    d.open("Look at this");
    d.view("first.eml", "The inner text.");
    for text in ["תוכנית לשבוע הבא", "נועה כהן", "<noa@x.com>", "to Ron, me", "deep.eml", "inner.pdf", "sheet.xlsx", "3 attachments"] {
        assert!(d.w.sees(text), "{text}: {:?}", d.w.texts());
    }
    assert!(!d.w.sees("Zoom"), "a mail isn't zoomed");
    d.w.shot("viewer-mail");
    // the mail in it, and back
    d.view("deep.eml", "Text of the third.");
    assert!(d.w.sees("The third one") && !d.w.sees("The inner text."));
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.w.sees("The inner text.") && !d.w.sees("Text of the third."), "{:?}", d.w.texts());
    // a PDF in it, saved from there
    d.view("inner.pdf", "Page 1 of 2");
    d.w.tap(icon::DOWNLOAD);
    d.w.settle();
    assert_eq!(std::fs::read(downloads().join("inner.pdf")).ok(), Some(pages(2)));
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.w.sees("The inner text."));
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.app().preview.is_none() && d.app().open.is_some() && !d.w.sees("The inner text."), "{:?} {:?}", d.app().preview.as_ref().map(|p| (&p.msg, p.at)), d.w.texts());
    // writing to somebody from it closes it
    d.view("first.eml", "The inner text.");
    d.w.tap("נועה כהן");
    d.w.run(0.4);
    d.w.shot("viewer-card");
    d.w.tap("Send email");
    d.w.run(0.6);
    assert!(d.app().preview.is_none(), "it hides the message");
    assert_eq!(d.compose().to.list.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["noa@x.com"]);
    let _ = std::fs::remove_dir_all(downloads());
}

#[test]
fn pictures_and_zooming() {
    let big = picture(3000, 1500);
    let mut d = box_of(|s| {
        s.mail_with("Ann <ann@x.com>", "Photos", &[("image/png", "big.png", &big), ("application/octet-stream", "tiny.png", &picture(40, 30)), ("text/plain", "notes.txt", "First line\nשורה בעברית\n\tthird".as_bytes()), ("application/zip", "all.zip", b"PK")], &["INBOX"], 10);
    });
    d.open("Photos");
    d.view("notes.txt", "First line");
    assert!(d.w.sees("File 3 of 3") && d.w.sees("    third"), "{:?}", d.w.texts());
    d.w.shot("viewer-text");
    // the next one is the first, and it's as big as fits
    d.w.key("ArrowRight");
    d.w.until_seen(10.0, "File 1 of 3");
    assert!(d.w.until(20.0, |a| a.viewed.place().1.x > 0.0));
    let (at, size) = d.place();
    assert!(at == Vec2::ZERO && (size.x - 1220.0).abs() < 1.0 && (size.y - 610.0).abs() < 1.0, "{size:?}");
    d.w.shot("viewer-picture");
    // bigger, by the keyboard: the middle stays in the middle
    for _ in 0..4 {
        d.w.key("Plus");
    }
    d.w.run(0.5);
    let (at, now) = d.place();
    assert!((now.x / size.x - 1.25f32.powi(4)).abs() < 0.01, "{now:?}");
    assert!((at.x - (now.x - 1400.0) / 2.0).abs() < 3.0 && (at.y - (now.y - 820.0) / 2.0).abs() < 3.0, "{at:?} of {now:?}");
    // dragged around
    d.w.drag(pos2(700.0, 450.0), pos2(500.0, 400.0));
    d.w.run(1.5);
    let moved = d.place().0;
    assert!((moved.x - at.x - 200.0).abs() < 40.0 && (moved.y - at.y - 50.0).abs() < 25.0, "{at:?} {moved:?}");
    d.w.shot("viewer-zoomed");
    // with Ctrl and the wheel: what's under the mouse stays there
    let mouse = pos2(1000.0, 300.0);
    let under = |d: &Desk, p: Pos2| {
        let (at, size) = d.place();
        (at + p.to_vec2() - vec2(0.0, 60.0)) / size
    };
    d.w.hover(mouse);
    let was = under(&d, mouse);
    d.w.frame(vec![egui::Event::Zoom(1.3)]);
    d.w.run(0.3);
    let is = under(&d, mouse);
    assert!((was - is).length() < 0.01 && d.place().1.x > now.x * 1.2, "{was:?} {is:?}");
    d.w.key("ctrl+0");
    d.w.run(0.3);
    assert_eq!(d.place(), (Vec2::ZERO, size));
    // a click on the picture does nothing, one next to it closes it
    d.w.click(pos2(700.0, 400.0));
    d.w.run(0.2);
    assert!(d.app().preview.is_some());
    d.w.key("ArrowRight");
    d.w.until_seen(10.0, "File 2 of 3");
    assert!(d.w.until(20.0, |a| a.viewed.place().1.x == 40.0), "a small one isn't blown up: {:?}", d.place());
    d.w.click(pos2(500.0, 300.0));
    d.w.run(0.3);
    assert!(d.app().preview.is_none() && d.app().open.is_some());
}

/// Animated pictures play in the mail and in the viewer, as in a browser; one that's meant to
/// play once stops at its last frame, and costs nothing from then on.
#[test]
fn pictures_that_move() {
    use crate::reel::tests::gif;
    use base64::Engine;
    use image::codecs::gif::Repeat;
    const RGB: [([u8; 3], u32); 3] = [([250, 0, 0], 1000), ([0, 250, 0], 1000), ([0, 0, 250], 1000)];
    let mut d = box_of(|s| {
        let data = |b: &[u8]| format!("data:image/gif;base64,{}", base64::engine::general_purpose::STANDARD.encode(b));
        let (on, once) = (gif((40, 20), &RGB, Some(Repeat::Infinite)), gif((41, 20), &RGB, None));
        s.page("Ann <ann@x.com>", "Party", &format!("<p>On and on:</p><img src=\"{}\" width=120 height=60><p>Only once:</p><img src=\"{}\" width=120 height=60>", data(&on), data(&once)), &["INBOX"], 5);
        s.mail_with("Ann <ann@x.com>", "A file", &[("image/gif", "wave.gif", &gif((300, 200), &RGB, Some(Repeat::Infinite)))], &["INBOX"], 10);
    });
    // which colors come after each other, and how long each stays
    let watch = |d: &mut Desk, p: Pos2, secs: f64| {
        let mut seen: Vec<(char, f64)> = vec![];
        let time = |d: &Desk| d.w.ctx.input(|i| i.time);
        let mut was = time(d);
        let end = was + secs;
        while was < end {
            d.w.run(0.05);
            let took = time(d) - was;
            was += took;
            let [r, g, b] = d.w.color(p);
            let c = match (r > 150, g > 150, b > 150) {
                (true, false, false) => 'r',
                (false, true, false) => 'g',
                (false, false, true) => 'b',
                _ => '?',
            };
            match seen.last_mut() {
                Some(l) if l.0 == c => l.1 += took,
                _ => seen.push((c, took)),
            }
        }
        seen
    };
    // (the first and the last are cut off)
    let even = |seen: &[(char, f64)]| {
        let order: String = seen.iter().map(|s| s.0).collect();
        assert!("rgbrgbrgbrgbrgb".contains(&order) && order.len() >= 5, "{seen:?}");
        assert!(seen[1..seen.len() - 1].iter().all(|s| (0.8..1.2).contains(&s.1)), "{seen:?}");
    };
    // (it takes a while until they're there)
    let plays = |d: &mut Desk, p: Pos2| {
        for _ in 0..400 {
            let [r, g, b] = d.w.color(p);
            if r < 100 && g > 150 && b < 100 {
                return;
            }
            d.w.run(0.1);
        }
        panic!("it doesn't move: {:?}", d.w.color(p));
    };
    d.open("Party");
    let (on, once) = (d.w.at("On and on:") + vec2(20.0, 50.0), d.w.at("Only once:") + vec2(20.0, 50.0));
    plays(&mut d, on);
    let seen = watch(&mut d, on, 6.0);
    even(&seen);
    assert!(d.w.until(20.0, |a| a.images.moving() == 1));
    let seen = watch(&mut d, once, 3.0);
    assert!(matches!(seen[..], [('b', _)]), "it's over: {seen:?}");
    assert_eq!(d.app().images.moving(), 1);
    // out of sight it stands still
    d.w.key("Escape");
    d.w.run(1.0);
    d.open("A file");
    d.w.run(0.5);
    let tile = d.w.at("One attachment") + vec2(60.0, 80.0);
    let still = watch(&mut d, tile, 3.0);
    assert!(matches!(still[..], [('r', _)]), "a file's tile stands still: {still:?}");
    d.w.click(tile);
    d.w.until_seen(20.0, "wave.gif");
    plays(&mut d, pos2(700.0, 440.0));
    let seen = watch(&mut d, pos2(700.0, 440.0), 6.0);
    even(&seen);
}

#[test]
fn long_pdfs_and_locked_ones() {
    let mut d = box_of(|s| {
        s.mail_with("Bank <bank@x.com>", "Papers", &[("application/pdf", "book.pdf", &pages(30)), ("application/pdf", "locked.pdf", &crate::pdf::locked()), ("application/pdf", "broken.pdf", b"nothing")], &["INBOX"], 10);
    });
    d.open("Papers");
    d.view("book.pdf", "Page 1 of 30");
    assert!(d.w.until(20.0, |a| a.viewed.drawn().len() >= 3), "{:?}", d.app().viewed.drawn());
    assert_eq!(d.app().viewed.drawn()[0], (0, 920));
    d.w.shot("viewer-pdf");
    d.w.key("End");
    d.w.until_seen(10.0, "Page 30 of 30");
    assert!(d.w.until(20.0, |a| a.viewed.drawn().iter().any(|p| p.0 == 29)));
    d.w.run(2.0);
    let here: Vec<usize> = d.app().viewed.drawn().iter().map(|p| p.0).collect();
    assert!(here.iter().all(|i| *i >= 25), "pages from far away don't stay: {here:?}");
    // smaller, and sharp in the new size
    d.w.tap(icon::ZOOM_OUT);
    assert!(d.w.until(20.0, |a| a.viewed.drawn().iter().any(|p| p.1 == 736)), "{:?}", d.app().viewed.drawn());
    d.w.run(1.0);
    d.w.shot("viewer-pdf-end");
    // locked with a password
    d.w.key("ArrowRight");
    d.w.until_seen(20.0, "Password required");
    d.w.run(0.3);
    assert!(!d.w.sees(icon::PRINT) || d.w.at(icon::PRINT).y > 100.0, "nothing to print yet");
    d.w.shot("viewer-locked");
    d.w.write("1234");
    d.w.key("Enter");
    d.w.until_seen(20.0, "That's not the password");
    d.w.run(0.3);
    d.w.write("56789");
    d.w.key("Enter");
    d.w.until_seen(20.0, "Page 1 of 1");
    d.w.run(0.3);
    assert!(d.w.at(icon::PRINT).y < 60.0);
    d.w.key("ArrowRight");
    d.w.until_seen(20.0, "can't be shown");
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.app().preview.is_none());
}

/// A whole web site as one page.
#[test]
fn a_very_long_page() {
    let file: Vec<u8> = String::from_utf8(pages(1)).unwrap().replace("[0 0 612 792]", "[0 0 61 7920]").into_bytes();
    let mut d = box_of(|s| {
        s.mail_with("Ann <ann@x.com>", "Papers", &[("application/pdf", "site.pdf", &file)], &["INBOX"], 10);
    });
    d.open("Papers");
    d.view("site.pdf", "Page 1 of 1");
    assert!(d.w.until(20.0, |a| !a.viewed.drawn().is_empty()));
    assert_eq!(d.app().viewed.drawn(), [(0, 61)]);
    d.w.run(0.5);
    assert!(!d.w.sees("can't be shown"));
}

#[test]
fn no_connection() {
    let mut d = box_of(|s| {
        s.mail_with("Ann <ann@x.com>", "Photos", &[("application/pdf", "a.pdf", &pages(1))], &["INBOX"], 10);
    });
    d.open("Photos");
    d.g.now().offline = true;
    d.tile("a.pdf");
    d.w.until_seen(40.0, "There's no connection to Gmail.");
    d.w.shot("viewer-offline");
    d.g.now().offline = false;
    d.w.tap("Try again");
    d.w.until_seen(20.0, "Page 1 of 1");
}

#[test]
fn printing() {
    let png = picture(60, 40);
    let mut d = box_of(|s| {
        let mut o = Outgoing {
            from: crate::mime::parse_address("Ann <ann@x.com>").unwrap(),
            to: parse_addresses("dana.viewer@gmail.com"),
            cc: vec![],
            bcc: vec![],
            subject: "To print: שלום".into(),
            html: Some("<p>Look</p><img src=\"cid:pic@1\"><script>bad()</script>".into()),
            text: "Look".into(),
            in_reply_to: String::new(),
            references: String::new(),
            files: vec![Part::new("two.pdf", "application/pdf", pages(2)), Part::new("photo.png", "image/png", png.clone())],
            reaction: None,
            calendar: None,
        };
        o.files.push(Part { cid: "pic@1".into(), ..Part::new("in.png", "image/png", png.clone()) });
        s.put(std::str::from_utf8(&crate::mime::build(&o)).unwrap(), None, &["INBOX"], crate::outbox::now_ms() - 60_000);
    });
    let page = |name: &str| std::fs::read_to_string(crate::print::folder().join(name)).unwrap_or_default();
    let data = {
        use base64::Engine;
        format!("src=\"data:image/png;base64,{}\"", base64::engine::general_purpose::STANDARD.encode(&png))
    };
    d.open("To print");
    d.w.tap(icon::PRINT);
    assert!(d.w.until(20.0, |a| a.toasts.iter().any(|t| t.text.contains("printing"))));
    let h = page("To print_ שלום.html");
    assert!(h.contains(&data) && !h.contains("bad()") && h.contains("window.print()") && h.contains("Attachments: <bdi>two.pdf</bdi>, <bdi>photo.png</bdi>"), "{h}");
    // files from the viewer
    // (a picture's tile only has its name on it under the mouse)
    let p = d.w.at("two.pdf") + vec2(200.0, -40.0);
    d.calm();
    // (what's shown first is the small picture from the tile: "Print" waits for the file)
    d.g.now().lag = std::time::Duration::from_millis(600);
    d.w.click(p);
    d.w.until_seen(20.0, "File 2 of 2");
    d.w.tap(icon::PRINT);
    assert!(page("photo.png.html").is_empty());
    d.g.now().lag = Default::default();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !page("photo.png.html").contains(&data) {
        assert!(std::time::Instant::now() < end, "{}", page("photo.png.html"));
        d.w.run(0.2);
    }
    d.w.key("ArrowLeft");
    d.w.until_seen(20.0, "Page 1 of 2");
    d.w.tap(icon::PRINT);
    while page("two.pdf.html").matches("<img src=\"data:image/png;base64,iVBOR").count() != 2 {
        assert!(std::time::Instant::now() < end, "no pages");
        d.w.run(0.2);
    }
    d.w.key("Escape");
    d.w.run(1.2);
    // a message that's still being written, with a picture in its text: that's only here
    d.write_to("ron@x.com", "Print me");
    d.w.write("See ");
    let p = egui::ColorImage::filled([30, 20], egui::Color32::from_rgb(200, 60, 30));
    d.w.frame(vec![egui::Event::PasteImage(std::sync::Arc::new(p))]);
    d.w.run(0.5);
    let bar = d.app().composes[0].ui.tools.unwrap();
    d.w.click(pos2(bar.left() + 299.0, bar.bottom() - 31.0));
    d.w.run(0.5);
    d.w.tap("Print");
    while !page("Print me.html").contains("src=\"data:image/png;base64,iVBOR") {
        assert!(std::time::Instant::now() < end, "{}", page("Print me.html"));
        d.w.run(0.2);
    }
    assert!(page("Print me.html").contains("See ") && page("Print me.html").contains("ron@x.com"));
    let _ = std::fs::remove_dir_all(crate::print::folder());
}
