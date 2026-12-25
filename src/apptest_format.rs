//! How what's written looks, with the whole app (see apptest.rs): every key and every button of the
//! formatting bar, undo and redo, copy and paste, links and pictures in the text, spelling.

use crate::apptest::{Desk, desk, mails};
use crate::rich::*;
use crate::theme::icon;
use egui::{Event, Modifiers, Pos2, pos2, vec2};

impl Desk {
    /// A new message with this text, and the cursor at its end.
    pub(crate) fn text(&mut self, body: &str) {
        self.write_to("ron@x.com", "Looks");
        self.w.write(body);
    }

    /// The text the way it'll go out.
    pub(crate) fn html(&self) -> String {
        let c = self.compose();
        c.rich.html(&c.body)
    }

    /// Selects this in the text (its first place).
    pub(crate) fn mark(&mut self, what: &str) {
        let c = self.compose();
        let a = c.body.find(what).map(|b| c.body[..b].chars().count()).unwrap_or_else(|| panic!("{what:?} isn't in {:?}", c.body));
        let id = c.ui.body_id.unwrap();
        crate::people::select(&self.w.ctx, id, (a, a + what.chars().count()));
        self.w.run(0.0);
        assert_eq!(self.compose().ui.sel, (a, a + what.chars().count()));
    }

    /// A button of the bars under the text.
    pub(crate) fn below(&self, ic: &str) -> Pos2 {
        let r = self.compose().ui.tools.expect("no bars");
        let found = self.w.seen().into_iter().rev().find(|t| t.0 == ic && r.contains(t.1.center()));
        found.unwrap_or_else(|| panic!("no such button: {:?}", self.w.texts())).1.center()
    }

    /// Clicks on one of them.
    pub(crate) fn hit(&mut self, ic: &str) {
        let p = self.below(ic);
        self.w.click(p);
        self.w.run(0.3);
    }

    /// Clicks on this, which is up to its right edge a menu's name (a long text's middle may be
    /// somewhere else).
    fn pick(&mut self, text: &str) {
        let r = self.w.find(text).unwrap_or_else(|| panic!("{text:?} isn't there: {:?}", self.w.texts()));
        self.w.click(r.left_center() + vec2(4.0, 0.0));
        self.w.run(0.3);
    }

    fn in_text(&self) -> bool {
        self.w.ctx.memory(|m| m.focused()) == self.compose().ui.body_id
    }
}

/// Every key that changes how the selected text looks, and its way back.
#[test]
fn looks_by_keyboard() {
    let mut d = desk("lookkeys", |s| mails(s, 2), |_| {});
    d.text("one two three");
    let plain = "<div>one two three</div>";
    assert_eq!(d.html(), plain);
    let around = |a: &str, b: &str| format!("<div>one {a}two{b} three</div>");
    // on and off again
    for (key, a, b) in [("ctrl+B", "<b>", "</b>"), ("ctrl+I", "<i>", "</i>"), ("ctrl+U", "<u>", "</u>"), ("ctrl+shift+X", "<strike>", "</strike>"), ("alt+shift+Num5", "<strike>", "</strike>")] {
        d.mark("two");
        d.w.key(key);
        assert_eq!(d.html(), around(a, b), "{key}");
        assert_eq!(d.compose().ui.sel, (4, 7), "it stays selected after {key}");
        d.w.key(key);
        assert_eq!(d.html(), plain, "{key} again");
    }
    // sizes: one up each time, up to the biggest, and down again to the smallest
    d.mark("two");
    for (key, size) in [("ctrl+shift+Plus", Some(4)), ("ctrl+shift+Equals", Some(6)), ("ctrl+shift+Plus", Some(6)), ("ctrl+shift+Minus", Some(4)), ("ctrl+shift+Minus", None), ("ctrl+shift+Minus", Some(1)), ("ctrl+shift+Minus", Some(1))] {
        d.w.key(key);
        let want = size.map_or(plain.to_string(), |s| around(&format!("<font size=\"{s}\">"), "</font>"));
        assert_eq!(d.html(), want, "{key}");
    }
    d.w.key("ctrl+Backslash");
    assert_eq!(d.html(), plain);
    // fonts: the next one, the one before
    d.w.key("ctrl+shift+Num6");
    assert_eq!(d.html(), around("<font face=\"times new roman, serif\">", "</font>"));
    d.w.key("ctrl+shift+Num6");
    assert_eq!(d.html(), around("<font face=\"monospace\">", "</font>"));
    d.w.key("ctrl+shift+Num5");
    d.w.key("ctrl+shift+Num5");
    d.w.key("ctrl+shift+Num5");
    assert_eq!(d.html(), plain);
    // whole lines: where they are, which way they go, quotes, steps in and out
    for (key, html) in [
        ("ctrl+shift+E", "<div style=\"text-align:center\">one two three</div>"),
        ("ctrl+shift+R", "<div style=\"text-align:right\">one two three</div>"),
        ("ctrl+shift+L", "<div style=\"text-align:left\">one two three</div>"),
        ("ctrl+shift+Comma", "<div dir=\"rtl\" style=\"text-align:left\">one two three</div>"),
        ("ctrl+shift+Period", "<div dir=\"ltr\" style=\"text-align:left\">one two three</div>"),
    ] {
        d.w.key(key);
        assert_eq!(d.html(), html, "{key}");
    }
    d.w.keys(&["ctrl+A", "Delete"]);
    d.w.write("first\nsecond");
    // (what's deleted takes its looks along, but the line is still the same one)
    println!("{}", d.html());
    d.w.keys(&["ctrl+A", "ctrl+shift+Num9"]);
    assert!(d.html().starts_with("<blockquote class=\"gmail_quote\"") && d.html().contains("first") && d.html().ends_with("</blockquote>"), "{}", d.html());
    d.w.key("ctrl+shift+Num9");
    assert!(!d.html().contains("blockquote"), "{}", d.html());
    d.w.key("ctrl+CloseBracket");
    d.w.key("ctrl+CloseBracket");
    assert_eq!(d.html().matches("<blockquote style=\"margin:0px 0px 0px 40px").count(), 2, "{}", d.html());
    d.w.key("ctrl+OpenBracket");
    assert_eq!(d.html().matches("<blockquote").count(), 1);
    d.w.key("ctrl+OpenBracket");
    d.w.key("ctrl+OpenBracket");
    assert!(!d.html().contains("blockquote"));
    for (key, tag) in [("ctrl+shift+Num7", "ol"), ("ctrl+shift+Num8", "ul")] {
        d.w.key(key);
        assert!(d.html().starts_with(&format!("<{tag}><li")) && d.html().ends_with(&format!("</li></{tag}>")), "{key}: {}", d.html());
        // Tab moves the items in, Shift+Tab out again
        d.w.key("Tab");
        assert_eq!(d.html().matches(&format!("<{tag}>")).count(), 2, "{}", d.html());
        d.w.key("shift+Tab");
        assert_eq!(d.html().matches(&format!("<{tag}>")).count(), 1, "{}", d.html());
        d.w.key(key);
        assert!(!d.html().contains("<li"), "{key} again: {}", d.html());
    }
    assert!(d.in_text());
    // with nothing selected it's what's typed next that looks so
    d.w.keys(&["ctrl+A", "Delete"]);
    d.w.write("a");
    d.w.key("ctrl+U");
    d.w.write("b");
    d.w.key("ctrl+U");
    d.w.write("c");
    assert!(d.html().contains("a<u>b</u>c"), "{}", d.html());
}

/// The same with the mouse: each button of the formatting bar, and the menus in it.
#[test]
fn looks_by_mouse() {
    let mut d = desk("lookbar", |s| mails(s, 2), |_| {});
    d.text("one two three");
    let plain = "<div>one two three</div>";
    let around = |a: &str, b: &str| format!("<div>one {a}two{b} three</div>");
    d.w.shot("format-bar");
    // a double click selects the word
    let two = d.w.word("two");
    d.w.double_click(two);
    d.w.run(0.2);
    assert_eq!(d.compose().ui.sel, (4, 7), "{:?}", d.compose().ui.sel);
    for (ic, a, b) in [(icon::BOLD, "<b>", "</b>"), (icon::ITALIC, "<i>", "</i>"), (icon::UNDERLINE, "<u>", "</u>")] {
        d.hit(ic);
        assert_eq!((d.html(), d.in_text()), (around(a, b), true));
        d.hit(ic);
        assert_eq!(d.html(), plain);
    }
    // the font: the menu says which it is, and the button too
    d.w.tap("Sans Serif");
    d.w.run(0.4);
    d.w.shot("font-menu");
    for (f, _) in FONTS {
        assert!(d.w.sees(f), "{f}");
    }
    d.pick("Georgia");
    assert_eq!(d.html(), around("<font face=\"georgia, serif\">", "</font>"));
    d.w.run(1.2);
    assert!(d.w.sees("Georgia") && !d.w.sees("Tahoma") && !d.w.sees("Sans Serif"));
    d.w.tap("Georgia");
    d.w.run(0.4);
    d.pick("Sans Serif");
    assert_eq!((d.html(), d.in_text()), (plain.to_string(), true));
    d.w.run(1.2);
    // the size
    for (name, html) in [("Huge", around("<font size=\"6\">", "</font>")), ("Large", around("<font size=\"4\">", "</font>")), ("Small", around("<font size=\"1\">", "</font>")), ("Normal", plain.to_string())] {
        d.hit(icon::TEXT_SIZE);
        if name == "Huge" {
            d.w.shot("size-menu");
        }
        d.pick(name);
        assert_eq!(d.html(), html, "{name}");
        d.w.run(1.2);
    }
    // colors: the background at the left, the text at the right; red is the second row's first
    let color = |d: &mut Desk, title: &str, col: usize, row: usize| {
        d.hit(icon::TEXT_COLOR);
        let t = d.w.find(title).unwrap();
        d.w.shot("color-menu");
        let y = t.bottom() + 6.0 + 9.0 + row as f32 * 18.0 + if row > 1 { 8.0 } else if row > 0 { 4.0 } else { 0.0 };
        d.w.click(pos2(t.left() + 9.0 + col as f32 * 18.0, y));
        d.w.run(1.2);
    };
    color(&mut d, "Text color", 0, 1);
    assert_eq!(d.html(), around("<font color=\"#ff0000\">", "</font>"));
    color(&mut d, "Background color", 2, 1);
    assert_eq!(d.html(), around("<font color=\"#ff0000\"><span style=\"background-color:#ffff00\">", "</span></font>"));
    d.w.shot("colored");
    // white behind it is what it has anyway
    color(&mut d, "Background color", 7, 0);
    assert_eq!(d.html(), around("<font color=\"#ff0000\">", "</font>"));
    // (what doesn't fit in the bar is behind the triangle at its end)
    let more = |d: &mut Desk| {
        let r = d.compose().ui.tools.unwrap();
        let last = d.w.seen().into_iter().filter(|t| r.contains(t.1.center()) && t.1.center().y < r.top() + 40.0).map(|t| t.1.right()).fold(0.0, f32::max);
        d.w.click(pos2(last + 18.0, r.top() + 22.0));
        d.w.run(0.4);
    };
    d.w.run(0.5);
    more(&mut d);
    d.w.shot("format-more");
    d.w.tap(icon::UNFORMAT);
    d.w.run(1.2);
    assert_eq!((d.html(), d.in_text()), (plain.to_string(), true));
    // lines
    for (ic, html) in [(icon::ALIGN_CENTER, "<div style=\"text-align:center\">one two three</div>"), (icon::ALIGN_RIGHT, "<div style=\"text-align:right\">one two three</div>"), (icon::ALIGN_LEFT, "<div style=\"text-align:left\">one two three</div>")] {
        // (the button shows how it is now)
        let now = [icon::ALIGN_LEFT, icon::ALIGN_CENTER, icon::ALIGN_RIGHT].into_iter().find(|i| d.w.sees(i)).unwrap();
        d.hit(now);
        d.w.shot("align-menu");
        d.w.tap(ic);
        d.w.run(1.2);
        assert_eq!(d.html(), html);
    }
    for (ic, start) in [(icon::NUMBERS, "<ol><li"), (icon::BULLETS, "<ul><li")] {
        d.hit(ic);
        assert!(d.html().starts_with(start), "{}", d.html());
    }
    d.hit(icon::BULLETS);
    assert!(!d.html().contains("<li"));
    for (ic, on, want) in [
        (icon::INDENT, "40px", true),
        (icon::OUTDENT, "40px", false),
        (icon::QUOTE, "gmail_quote", true),
        (icon::QUOTE, "gmail_quote", false),
        (icon::STRIKE, "<strike>", true),
        (icon::STRIKE, "<strike>", false),
        (icon::RTL, "dir=\"rtl\"", true),
        (icon::RTL, "dir=\"rtl\"", false),
        (icon::LTR, "dir=\"ltr\"", true),
    ] {
        // (in the bar if there's room for it, else behind the triangle)
        let r = d.compose().ui.tools.unwrap();
        if !d.w.seen().iter().any(|t| t.0 == ic && r.contains(t.1.center())) {
            more(&mut d);
        }
        d.w.tap(ic);
        d.w.run(1.2);
        assert_eq!(d.html().contains(on), want, "{on}: {}", d.html());
    }
    assert!(d.in_text());
}

/// Step by step back and forward again, by keys and by the two buttons.
#[test]
fn undo_and_redo() {
    let mut d = desk("undoredo", |s| mails(s, 2), |_| {});
    d.text("first");
    // (a pause: another step)
    d.w.run(2.0);
    d.w.write(" second");
    d.mark("first");
    d.w.key("ctrl+B");
    let (one, two, bold) = ("<div>first</div>", "<div>first second</div>", "<div><b>first</b> second</div>");
    assert_eq!(d.html(), bold);
    d.w.key("ctrl+Z");
    assert_eq!(d.html(), two);
    d.w.key("ctrl+Z");
    assert_eq!(d.html(), one);
    d.w.key("ctrl+Y");
    assert_eq!(d.html(), two);
    d.w.key("ctrl+shift+Z");
    assert_eq!((d.html().as_str(), d.compose().ui.sel), (bold, (0, 5)));
    // nothing left to do again: nothing happens
    d.w.key("ctrl+Y");
    assert_eq!(d.html(), bold);
    d.hit(icon::UNDO);
    d.hit(icon::UNDO);
    assert_eq!((d.html().as_str(), d.in_text()), (one, true));
    d.hit(icon::REDO);
    assert_eq!(d.html(), two);
    d.hit(icon::UNDO);
    d.hit(icon::UNDO);
    assert_eq!(d.compose().body, "");
    // the end of the line: the button is grey and does nothing; typing makes "Redo" useless
    d.hit(icon::UNDO);
    d.w.write("new");
    d.hit(icon::REDO);
    assert_eq!((d.compose().body.as_str(), d.in_text()), ("new", true));
}

/// Out and in again, with what it looks like: by keys and by the menu of a right click.
#[test]
fn cut_copy_paste() {
    let mut d = desk("cutcopy", |s| mails(s, 2), |s| s.undo_send = 0);
    d.text("one two three");
    d.mark("two");
    d.w.key("ctrl+B");
    d.w.key("ctrl+C");
    assert_eq!(d.w.copied, "two");
    d.w.key("End");
    let was = d.w.copied.clone();
    d.w.paste(&was);
    assert_eq!(d.html(), "<div>one <b>two</b> three<b>two</b></div>");
    // without its looks
    d.w.key("ctrl+I");
    d.w.key("ctrl+shift+V");
    assert_eq!(d.compose().body, "one two threetwotwo");
    assert!(d.html().contains("<b>two</b><"), "{}", d.html());
    d.w.keys(&["ctrl+Z"]);
    // something else was copied in the meantime, in another program
    d.w.paste("else");
    assert!(d.compose().body.ends_with("twoelse"));
    d.mark("one ");
    d.w.key("ctrl+X");
    assert_eq!((d.w.copied.as_str(), d.compose().body.as_str()), ("one ", "two threetwoelse"));
    d.w.key("ctrl+Z");
    assert!(d.compose().body.starts_with("one two"));
    // nothing selected: nothing happens to it
    d.w.key("Home");
    d.w.key("ctrl+X");
    d.w.key("ctrl+C");
    assert_eq!((d.w.copied.as_str(), d.compose().body.starts_with("one two")), ("one ", true));
    // the menu
    d.w.keys(&["ctrl+A", "Delete"]);
    d.w.write("alpha beta gamma");
    let menu = |d: &mut Desk, word: &str, item: &str| {
        let p = d.w.word(word);
        d.w.right_click(p);
        d.w.run(0.4);
        d.w.shot("text-menu");
        d.w.tap(item);
        d.w.run(1.2);
    };
    d.mark("beta");
    menu(&mut d, "beta", "Copy");
    assert_eq!((d.w.copied.as_str(), d.compose().body.as_str(), d.compose().ui.sel), ("beta", "alpha beta gamma", (6, 10)));
    d.mark("beta ");
    menu(&mut d, "beta", "Cut");
    assert_eq!((d.w.copied.as_str(), d.compose().body.as_str()), ("beta ", "alpha gamma"));
    // (a right click puts the cursor where it is)
    menu(&mut d, "gamma", "Select all");
    assert_eq!(d.compose().ui.sel, (0, 11));
    menu(&mut d, "alpha", "Paste");
    assert_eq!(d.compose().body, "beta ");
    assert!(d.in_text());
    d.w.write("x");
    menu(&mut d, "beta", "Paste without formatting");
    assert_eq!(d.compose().body, "bebeta ta x", "in the middle of the word, where the click was");
    // two lines, a list among them: still a list in another message
    d.w.keys(&["ctrl+A", "Delete"]);
    d.w.write("milk\neggs");
    d.w.keys(&["ctrl+A", "ctrl+shift+Num8", "ctrl+A", "ctrl+C"]);
    let was = d.w.copied.clone();
    assert_eq!(was, "   - milk\n   - eggs");
    d.w.key("ctrl+Enter");
    d.gone();
    d.text("");
    d.w.paste(&was);
    assert_eq!(d.html(), "<ul><li style=\"margin-left:15px\">milk</li><li style=\"margin-left:15px\">eggs</li></ul>");
}

/// Links: by the dialog, on what's selected or new; what's under one, and what becomes one by
/// itself.
#[test]
fn links_in_the_text() {
    let mut d = desk("textlinks", |s| mails(s, 2), |s| s.undo_send = 0);
    d.text("see our page today");
    d.mark("our page");
    d.w.key("ctrl+K");
    d.w.run(0.6);
    d.w.shot("link-dialog");
    d.w.write("example.com/a?b=1&c=2");
    d.w.key("Enter");
    d.w.run(1.2);
    assert_eq!(d.html(), "<div>see <a href=\"https://example.com/a?b=1&amp;c=2\">our page</a> today</div>");
    assert!(d.in_text());
    // the cursor in it: where it goes, "Change" and "Remove"
    let p = d.w.word("page");
    d.w.click(p);
    d.w.run(0.3);
    assert!(d.w.sees("Go to link:") && d.w.sees("https://example.com/a?b=1&c=2"));
    d.w.shot("link-under");
    d.w.tap("https://example.com/a?b=1&c=2");
    d.w.run(0.3);
    assert_eq!(d.w.launched("example.com/a?b=1"), "https://example.com/a?b=1&c=2");
    d.w.tap("Change");
    d.w.run(0.6);
    d.w.keys(&["ctrl+A"]);
    d.w.write("dana@x.com");
    d.w.shot("link-change");
    d.w.tap("Apply");
    d.w.run(1.2);
    assert_eq!(d.html(), "<div>see <a href=\"mailto:dana@x.com\">our page</a> today</div>");
    let p = d.w.word("page");
    d.w.click(p);
    d.w.run(0.3);
    d.w.tap("Remove");
    d.w.run(0.3);
    assert_eq!((d.html().as_str(), d.in_text()), ("<div>see our page today</div>", true));
    assert!(!d.w.sees("Go to link:"));
    // a new one, by the button: both its text and where it goes; Esc changes nothing
    d.w.key("End");
    d.w.write(" ");
    d.hit(icon::LINK);
    d.w.run(0.6);
    d.w.write("or here");
    d.w.key("Tab");
    d.w.write("https://other.org");
    d.w.shot("link-new");
    d.w.key("Enter");
    d.w.run(1.2);
    assert_eq!(d.compose().body, "see our page today or here");
    d.w.write("!");
    assert!(d.html().ends_with("<a href=\"https://other.org\">or here</a>!</div>"), "{}", d.html());
    let was = d.html();
    d.w.key("ctrl+K");
    d.w.run(0.6);
    d.w.write("no");
    d.w.key("Escape");
    d.w.run(1.2);
    assert_eq!((d.html(), d.app().composes.len(), d.in_text()), (was, 1, true));
    // typed ones become links on their own
    d.w.keys(&["ctrl+A", "Delete"]);
    d.w.write("www.dana.org and ron@x.com, ok");
    d.w.key("ctrl+Enter");
    d.gone();
    let html = d.sent()[0].html.clone().unwrap();
    assert!(html.contains("<a href=\"http://www.dana.org\">www.dana.org</a>") && html.contains("<a href=\"mailto:ron@x.com\">ron@x.com</a>,"), "{html}");
}

/// A picture in the text: its sizes, out again, and along with what's copied.
#[test]
fn pictures_in_the_text() {
    let mut d = desk("textpics", |s| mails(s, 2), |s| s.undo_send = 0);
    d.text("before ");
    let p = egui::ColorImage::filled([900, 600], egui::Color32::from_rgb(60, 120, 200));
    d.w.frame(vec![Event::PasteImage(std::sync::Arc::new(p))]);
    d.w.run(0.6);
    d.w.write(" after");
    let size = |d: &Desk| {
        let h = d.html();
        let w = h.split("width=\"").nth(1).and_then(|x| x.split('"').next()).map(|w| w.parse::<u32>().unwrap());
        (w, h.matches("<img").count())
    };
    let (w, n) = size(&d);
    assert!(n == 1 && w.is_some_and(|w| w > 300 && w < 900), "{}", d.html());
    d.w.shot("picture-in");
    // a click on it: its sizes
    let at = pos2(1000.0, 560.0);
    d.w.click(at);
    d.w.run(0.3);
    d.w.shot("picture-menu");
    d.w.tap("Small");
    d.w.run(0.3);
    assert_eq!(size(&d), (Some(200), 1));
    d.w.tap("Original size");
    d.w.run(0.3);
    assert_eq!(size(&d), (Some(900), 1));
    d.w.tap("Best fit");
    d.w.run(0.3);
    assert_eq!(size(&d), (w, 1));
    // all of it copied into another message: the picture comes along
    d.w.keys(&["ctrl+A", "ctrl+C"]);
    let was = d.w.copied.clone();
    assert!(was.contains("before") && was.contains("[image: image.png]"), "{was:?}");
    d.w.key("ctrl+Enter");
    d.gone();
    d.text("");
    d.w.paste(&was);
    d.w.run(0.4);
    assert_eq!((size(&d), d.compose().files.len()), ((w, 1), 1));
    d.w.shot("picture-copied");
    d.w.click(at);
    d.w.run(0.3);
    d.w.tap("Remove");
    d.w.run(0.3);
    assert_eq!((size(&d).1, d.compose().body.as_str(), d.in_text()), (0, "before  after", true));
    d.w.key("ctrl+Enter");
    d.gone();
    // a picture that isn't in the text any more doesn't go out with it
    let sent = d.sent();
    assert_eq!((sent[0].attachments.len(), sent[1].attachments.len()), (1, 0), "{:?}", sent[1].attachments);
}

/// What Windows takes for a mistake is underlined; a right click offers what was meant.
#[test]
fn spelling() {
    if !crate::spell::available() {
        return;
    }
    let mut d = desk("spelling", |s| mails(s, 2), |_| {});
    d.text("I recieve thier leters ");
    d.w.run(0.2);
    d.w.shot("spelling");
    let p = d.w.word("recieve");
    d.w.right_click(p);
    d.w.run(0.4);
    d.w.shot("spelling-menu");
    d.w.tap("receive");
    d.w.run(1.2);
    assert_eq!((d.compose().body.as_str(), d.in_text()), ("I receive thier leters ", true));
    // what isn't meant to be changed
    let p = d.w.word("leters");
    d.w.right_click(p);
    d.w.run(0.4);
    d.w.tap("Ignore");
    d.w.run(1.2);
    let p = d.w.word("leters");
    d.w.right_click(p);
    d.w.run(0.4);
    assert!(!d.w.sees("Ignore") && d.w.sees("Select all"));
    d.w.key("Escape");
    d.w.run(1.2);
    assert_eq!(d.compose().body, "I receive thier leters ");
    // switched off in the menu at the bottom
    d.hit(icon::MORE_V);
    d.w.tap("Check spelling");
    d.w.run(1.2);
    assert!(!d.app().s.spellcheck);
    let p = d.w.word("thier");
    d.w.right_click(p);
    d.w.run(0.4);
    assert!(!d.w.sees("Ignore") && d.w.sees("Select all"), "{:?}", d.w.texts());
}

/// "Plain text mode": the looks go, and the mail is one without any.
#[test]
fn plain_text() {
    let mut d = desk("plaintext", |s| mails(s, 2), |s| s.undo_send = 0);
    d.text("bold and\nmilk");
    d.mark("bold");
    d.w.key("ctrl+B");
    d.mark("milk");
    d.w.key("ctrl+shift+Num8");
    d.hit(icon::MORE_V);
    d.w.shot("compose-more");
    d.w.tap("Plain text mode");
    d.w.run(1.2);
    let c = d.compose();
    assert_eq!((c.plain, c.body.as_str(), c.rich.is_plain()), (true, "bold and\n   - milk", true));
    d.w.shot("plain-mode");
    // no formatting bar, and its keys do nothing
    assert!(!d.w.sees(icon::BOLD) && !d.w.sees(icon::LINK) && !d.w.sees(icon::FORMAT));
    d.mark("bold");
    d.w.keys(&["ctrl+B", "ctrl+K"]);
    d.w.run(0.3);
    assert!(d.compose().rich.is_plain() && d.app().popup.is_none());
    d.w.key("End");
    d.w.write(" www.x.com");
    d.w.key("ctrl+Enter");
    d.gone();
    let m = &d.sent()[0];
    assert_eq!((m.html.as_deref(), m.text.as_deref().map(|t| t.replace("\r\n", "\n").trim_end().to_string())), (None, Some("bold and www.x.com\n   - milk".to_string())));
    // the next one has them again
    d.text("x");
    assert!(!d.compose().plain && d.w.sees(icon::BOLD));
}

/// An emoji by its name, by a click, and several with Shift.
#[test]
fn emoji_in_the_text() {
    let mut d = desk("emojitext", |s| mails(s, 2), |_| {});
    d.text("nice ");
    d.hit(icon::SMILE);
    d.w.run(0.4);
    d.w.shot("emoji");
    d.w.write("thumbs up");
    d.w.run(0.3);
    assert!(d.w.sees("👍") && !d.w.sees("😃"));
    d.w.key("Enter");
    d.w.run(1.2);
    assert_eq!((d.compose().body.as_str(), d.in_text()), ("nice 👍", true));
    d.hit(icon::SMILE);
    d.w.run(0.6);
    // (the search is empty again)
    let grin = d.w.at("😀");
    let first = d.w.seen().into_iter().filter(|t| t.0 == "😀").map(|t| t.1.center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or(grin);
    d.w.click_with(first, Modifiers::SHIFT);
    d.w.click_with(first, Modifiers::SHIFT);
    assert_eq!((d.compose().body.as_str(), d.in_text()), ("nice 👍😀😀", true));
    d.w.key("Escape");
    d.w.run(1.2);
    assert_eq!((d.app().composes.len(), d.w.sees("😃")), (1, false));
    d.hit(icon::SMILE);
    d.w.run(0.6);
    d.w.write("nothing like it");
    d.w.run(0.3);
    assert!(d.w.sees("No emoji found"));
    d.w.key("Escape");
    d.w.run(1.2);
    assert_eq!((d.app().composes.len(), d.in_text()), (1, true));
    d.w.write("!");
    assert_eq!(d.compose().body, "nice 👍😀😀!");
}

/// Files that can't go along: it says which and why, and the others are attached.
#[test]
fn files_that_dont_fit() {
    let mut d = desk("nofit", |s| mails(s, 2), |_| {});
    let id = d.write_to("ron@x.com", "Files");
    let good = d.file("good.txt", b"fine");
    let dir = good.parent().unwrap().join("a folder");
    std::fs::create_dir_all(&dir).unwrap();
    let huge = d.file("huge.bin", b"");
    std::fs::File::options().write(true).open(&huge).unwrap().set_len(26 * 1024 * 1024).unwrap();
    let gone = good.parent().unwrap().join("gone.txt");
    let used = d.file("used.txt", b"by another program");
    let held = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().write(true), 0).open(&used).unwrap();
    d.w.app.attach(id, vec![good, dir, huge, gone, used], false);
    assert!(d.w.until(20.0, |a| a.popup.is_some()));
    d.w.run(0.5);
    d.w.shot("files-wrong");
    assert_eq!(d.compose().files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["good.txt"]);
    let all = d.w.texts().join(" ");
    drop(held);
    for part in ["Not everything was attached", "\"a folder\" is a folder", "\"huge.bin\" is larger than 25 MB", "\"gone.txt\" isn't there any more.", "\"used.txt\" can't be read: another program is using it."] {
        assert!(all.contains(part), "{part:?} isn't in {all}");
    }
    d.w.key("Enter");
    d.w.run(1.2);
    assert!(d.app().popup.is_none());
    // all together no more than 25 MB either
    let ten: Vec<_> = (0..3).map(|k| d.file(&format!("ten{k}.bin"), &vec![k as u8; 10 * 1024 * 1024])).collect();
    d.w.app.attach(id, ten, false);
    assert!(d.w.until(20.0, |a| a.popup.is_some()));
    d.w.run(0.5);
    let names: Vec<_> = d.compose().files.iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["good.txt", "ten0.bin", "ten1.bin"]);
    assert!(d.w.texts().join(" ").contains("\"ten2.bin\" wasn't attached"));
    d.w.key("Escape");
    d.w.run(0.5);
    assert_eq!(d.app().composes.len(), 1, "Esc only closed the warning");
    // the × of a file
    let y = d.w.at("ten0.bin").y;
    let x = d.w.seen().into_iter().filter(|t| t.0 == icon::CLOSE && (t.1.center().y - y).abs() < 8.0).last().unwrap().1.center();
    d.w.click(x);
    d.w.run(0.3);
    assert_eq!(d.compose().files.len(), 2);
}
