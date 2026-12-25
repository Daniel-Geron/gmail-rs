//! The mail that's answered or forwarded, in the message being written (see apptest.rs): "•••"
//! brings it into the text, where it can be changed and answered in between, as in Gmail.

use crate::apptest::{Desk, desk, mails};
use crate::compose::Kind;
use crate::theme::icon;
use egui::{Pos2, pos2, vec2};

const ASK: &str = "<div dir=ltr>Shall we meet at <b>eight</b>?<div>Which place do you like?</div><div><br></div><div>Cheers</div></div>";

impl Desk {
    /// The "•••" under the text that's being written.
    fn pill(&self) -> Pos2 {
        let r = self.w.ctx.read_response(self.compose().ui.body_id.unwrap()).expect("no text box").rect;
        pos2(r.left() + 13.0, r.bottom() + 12.5)
    }

    /// Puts the cursor at the end of the line with this word in it (of the message being written).
    fn at_end_of(&mut self, word: &str) {
        let p = self.w.word(word);
        self.w.click(p);
        self.w.key("End");
    }

    /// Clicks on it.
    fn unfold(&mut self) {
        let p = self.pill();
        self.w.click(p);
        self.w.run(0.4);
    }

    fn typing(&self) -> bool {
        self.w.ctx.memory(|m| m.focused()) == self.compose().ui.body_id
    }
}

/// "•••" in an answer: the mail comes into the text, the cursor stays, and nothing else changes.
#[test]
fn the_dots_in_an_answer() {
    let mut d = desk("quotedots", |s| drop(s.page("Ron <ron@x.com>", "Plan", ASK, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.open("Plan");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Fine");
    assert!(d.w.until(20.0, |a| a.composes[0].saved_note == "Draft saved"));
    d.calm();
    let p = d.pill();
    d.w.hover(p);
    d.w.run(1.2);
    d.w.shot("dots-in");
    assert!(d.w.sees("Show trimmed content") && !d.compose().body.contains("eight"), "{:?}", d.w.texts());
    d.unfold();
    d.w.shot("dots-out");
    let c = d.compose();
    assert!(c.body.starts_with("Fine\n\nOn ") && c.body.ends_with("wrote:\nShall we meet at eight?\nWhich place do you like?\n\nCheers"), "{:?}", c.body);
    assert!(d.typing() && c.ui.sel == (4, 4), "the cursor is where it was");
    assert!(c.dirty_since.is_none() && c.quote_html.is_none(), "it's still the same mail");
    d.w.write(" by me");
    assert!(d.compose().body.starts_with("Fine by me\n\nOn "));
    // undone and done again: only what was written
    d.w.key("ctrl+Z");
    d.w.key("ctrl+Z");
    assert!(d.compose().body.starts_with("\n\nOn ") && d.compose().body.ends_with("\n\nCheers"), "{:?}", d.compose().body);
    d.w.keys(&["ctrl+Y", "ctrl+Y"]);
    d.w.key("ctrl+Enter");
    d.gone();
    // what wasn't touched goes out the way it came
    let sent = d.sent().remove(0);
    let html = sent.html.unwrap();
    assert!(html.contains("<div dir=\"ltr\">Shall we meet at <b>eight</b>?<div>Which place do you like?</div>") && html.contains("Fine by me"), "{html}");
    assert!(sent.text.unwrap().replace("\r\n", "\n").contains("wrote:\n\n> Shall we meet at eight?"));
    // ... and is behind "•••" in the conversation
    d.w.run(1.0);
    d.w.shot("dots-sent");
    assert!(d.w.sees("Fine by me") && d.w.texts().iter().filter(|t| t.contains("Which place do you like?")).count() <= 1, "{:?}", d.w.texts());
}

/// Answers between the lines: Enter leaves the quote, Shift+Enter doesn't.
#[test]
fn answered_line_by_line() {
    let mut d = desk("quotelines", |s| drop(s.page("Ron <ron@x.com>", "Plan", ASK, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.open("Plan");
    d.w.press('r');
    d.w.run(0.6);
    d.unfold();
    assert!(d.typing());
    d.at_end_of("meet");
    d.w.key("Enter");
    d.w.write("Yes, eight is good.");
    d.at_end_of("Which");
    d.w.key("Enter");
    d.w.write("The one by the river,");
    d.w.key("Enter");
    d.w.write("next to the bridge.");
    d.w.shot("lines-written");
    let c = d.compose();
    assert!(c.body.ends_with("wrote:\nShall we meet at eight?\nYes, eight is good.\nWhich place do you like?\nThe one by the river,\nnext to the bridge.\n\nCheers"), "{:?}", c.body);
    assert_eq!(c.own_parts().len(), 4, "{:?}", c.own_parts());
    // inside of the quote with Shift
    d.at_end_of("Cheers");
    d.w.key("shift+Enter");
    d.w.write("Ron Cohen");
    let c = d.compose();
    let q = c.html().rsplit("<blockquote").next().unwrap().to_string();
    assert!(q.contains("Cohen") && c.own_parts().len() == 4, "{}", c.html());
    // left alone and opened again it's all there
    d.w.click(pos2(284.0, 90.0));
    d.w.run(0.5);
    d.calm();
    d.w.run(8.0);
    d.calm();
    let html = d.compose_html_in_gmail();
    assert!(html.contains("</blockquote></div><div>Yes, eight is good.</div><div class=\"gmail_quote gmail_quote_container\"><blockquote"), "{html}");
    // (the cursor is where it was)
    let at = d.compose().ui.sel;
    d.open("Plan");
    d.w.run(0.8);
    d.w.press('r');
    d.w.run(0.6);
    assert!(d.typing() && d.compose().ui.sel == at && at.0 == d.compose().body.chars().count(), "{at:?} {:?}", d.compose().ui.sel);
    d.w.click(pos2(284.0, 90.0));
    d.w.run(0.5);
    // also when it comes from Gmail, on another day
    d.open_again();
    d.calm();
    d.open("Plan");
    d.w.run(0.8);
    d.w.shot("lines-again");
    let c = d.compose();
    assert!(c.body.ends_with("\nnext to the bridge.\n\nCheers\nRon Cohen") && c.own_parts().len() == 4, "{:?} {:?}", c.body, c.own_parts());
    // the cursor is where one's own text goes, and not in the mail that's answered
    assert_eq!(c.ui.sel, (0, 0));
    d.w.press('r');
    d.w.run(0.6);
    assert!(d.typing() && d.compose().ui.sel == (0, 0));
    d.w.write("In short: yes");
    assert!(d.compose().body.starts_with("In short: yes\n"), "{:?}", d.compose().body);
    d.at_end_of("bridge.");
    d.w.write(" OK?");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent().remove(0);
    let (html, text) = (sent.html.unwrap(), sent.text.unwrap().replace("\r\n", "\n"));
    assert!(html.contains("<div>next to the bridge. OK?</div>") && html.contains("<b>eight</b>"), "{html}");
    assert!(text.contains("> Shall we meet at eight?\nYes, eight is good.\n> Which place do you like?\nThe one by the river,\nnext to the bridge. OK?\n>\n> Cheers\n> Ron Cohen"), "{text}");
    // everybody sees the answers, with what they answer; only what comes after the last is folded
    d.w.run(1.0);
    d.w.shot("lines-sent");
    assert!(["Yes, eight is good.", "The one by the river,", "next to the bridge. OK?"].iter().all(|t| d.w.sees(t)) && !d.w.sees("Cohen"), "{:?}", d.w.texts());
}

impl Desk {
    /// The HTML of the only draft in Gmail.
    fn compose_html_in_gmail(&self) -> String {
        let g = self.g.now();
        assert_eq!(g.drafts.len(), 1);
        g.drafts.values().next().unwrap().read().html.unwrap()
    }
}

/// A forwarded mail is in the text from the start; it goes on as it came, or as it was changed.
#[test]
fn forwarding() {
    let png = {
        let mut out = std::io::Cursor::new(vec![]);
        image::RgbImage::from_pixel(120, 60, image::Rgb([60, 120, 200])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, out.into_inner())
    };
    let raw = |k: usize| format!(
        "From: Ron <ron@x.com>\r\nTo: dana@x.com\r\nSubject: Plan {k}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n--m\r\nContent-Type: multipart/related; boundary=r\r\n\r\n--r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{ASK}<div><img src=\"cid:pic1\"></div>\r\n--r\r\nContent-Type: image/png; name=\"map.png\"\r\nContent-ID: <pic1>\r\nContent-Disposition: inline; filename=\"map.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n--r--\r\n--m\r\nContent-Type: text/plain; name=\"list.txt\"\r\nContent-Disposition: attachment; filename=\"list.txt\"\r\n\r\nmilk\r\n--m--\r\n"
    );
    let mut d = desk("quoteforward", |s| (0..2).for_each(|k| drop(s.put(&raw(k), None, &["INBOX"], chrono::Utc::now().timestamp_millis() - 60_000))), |s| s.undo_send = 0);
    for (k, changed) in [false, true].into_iter().enumerate() {
        d.open(&format!("Plan {k}"));
        d.w.press('f');
        d.w.run(0.8);
        d.calm();
        d.w.run(0.4);
        d.w.shot(if changed { "forward-text-2" } else { "forward-text" });
        let c = d.compose();
        assert!(c.body.starts_with("\n\n---------- Forwarded message ---------\nFrom: Ron <ron@x.com>\nDate: ") && c.body.ends_with("Which place do you like?\n\nCheers\n\u{fffc}"), "{:?}", c.body);
        assert_eq!(c.files.iter().map(|f| (f.name.as_str(), f.is_file(), f.from.is_none())).collect::<Vec<_>>(), [("list.txt", true, true), ("map.png", false, true)]);
        // the keyboard is in To
        d.w.write("noa@x.com");
        d.w.key("Enter");
        if changed {
            d.at_end_of("Which");
            d.w.write(" (I don't)");
        }
        // above it: the text of one's own
        let head = d.w.word("Forwarded");
        d.w.click(head - vec2(0.0, 40.0));
        d.w.write("FYI");
        assert!(d.compose().body.starts_with("FYI\n\n-----"), "{:?}", d.compose().body);
        d.w.key("ctrl+Enter");
        d.gone();
        let sent = d.sent().pop().unwrap();
        let html = sent.html.unwrap();
        assert_eq!((sent.subject.trim_end_matches([' ', '0', '1']), sent.attachments.iter().map(|a| a.filename.as_str()).collect::<Vec<_>>()), ("Fwd: Plan", vec!["map.png", "list.txt"]));
        assert!(html.contains("FYI") && html.contains("<b>eight</b>") && html.contains("cid:pic1"), "{html}");
        // (untouched it's the very same mail)
        assert_eq!((html.contains("<div dir=\"ltr\">Shall we"), html.contains("(I don't)")), (!changed, changed), "{html}");
        d.w.press('u');
        d.w.run(1.0);
        d.calm();
    }
}

/// Another kind of answer while the mail is in the text.
#[test]
fn another_kind() {
    let mut d = desk(
        "quotekind",
        |s| {
            let me = s.me.clone();
            s.put(&format!("From: Ron <ron@x.com>\r\nTo: {me}, noa@x.com\r\nSubject: Plan\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{ASK}"), None, &["INBOX"], chrono::Utc::now().timestamp_millis() - 60_000);
        },
        |s| s.undo_send = 0,
    );
    d.open("Plan");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Hi");
    d.unfold();
    let kind = |d: &mut Desk, name: &str| {
        let r = d.w.ctx.read_response(d.compose().ui.body_id.unwrap()).unwrap().rect;
        let arrow = d.w.seen().into_iter().rev().find(|t| [icon::REPLY, icon::REPLY_ALL, icon::FORWARD].contains(&t.0.as_str()) && t.1.bottom() < r.top() && t.1.bottom() > r.top() - 60.0).expect("the menu of its kind");
        d.w.click(arrow.1.center());
        d.w.run(0.3);
        d.w.tap(name);
        d.w.run(0.5);
        d.calm();
    };
    let body = d.compose().body.clone();
    kind(&mut d, "Reply to all");
    assert_eq!((d.compose().kind, d.compose().body.as_str(), d.compose().cc.list.len()), (Kind::ReplyAll, body.as_str(), 1));
    kind(&mut d, "Forward");
    d.w.shot("kind-forward");
    let c = d.compose();
    assert!(c.kind == Kind::Forward && c.body.starts_with("Hi\n\n---------- Forwarded") && !c.body.contains("wrote:") && c.body.matches("Shall we meet").count() == 1, "{:?}", c.body);
    kind(&mut d, "Reply");
    let c = d.compose();
    assert!(c.body == "Hi" && c.quote_html.is_some() && !c.show_quote, "{:?}", c.body);
    // answered in between: that stays, whatever it becomes
    d.unfold();
    d.at_end_of("meet");
    d.w.key("Enter");
    d.w.write("Yes!");
    let body = d.compose().body.clone();
    kind(&mut d, "Forward");
    assert_eq!((d.compose().body.as_str(), d.compose().subject.as_str(), d.compose().quote_html.is_none()), (body.as_str(), "Fwd: Plan", true));
}

/// A mail that's made of tables and pictures: it's shown as it is, and can be taken out.
#[test]
fn a_mail_that_is_more_than_text() {
    const NEWS: &str = "<table width=400 bgcolor='#eeeeee'><tr><td>Big news</td><td align=right>Today</td></tr></table>";
    let mut d = desk("quotetable", |s| drop(s.page("Shop <shop@x.com>", "News", NEWS, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.open("News");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Stop");
    d.unfold();
    d.w.shot("table-shown");
    assert!(d.w.sees("Edit") && d.w.sees("Remove") && d.compose().body == "Stop" && d.compose().show_quote);
    // all of it is there to see, not another "•••"
    let news = |d: &Desk| d.w.texts().iter().filter(|t| t.contains("Big news")).count();
    assert!(news(&d) == 2 && d.w.texts().iter().any(|t| t.contains("wrote:")), "{:?}", d.w.texts());
    // and one goes on writing where one was
    d.w.write(" it");
    assert_eq!(d.compose().body, "Stop it");
    // folded again
    d.unfold();
    assert!(!d.w.sees("Remove") && !d.compose().show_quote && news(&d) == 1);
    // in the text it's only words, but nobody loses the rest because of that
    d.unfold();
    d.w.tap("Edit");
    d.w.run(0.4);
    assert!(d.compose().body.contains("wrote:\nBig news Today") && d.typing(), "{:?}", d.compose().body);
    d.w.key("ctrl+Enter");
    d.gone();
    assert!(d.sent()[0].html.as_ref().unwrap().contains("<table"), "{:?}", d.sent()[0].html);
    // taken out
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Really");
    d.unfold();
    d.w.tap("Remove");
    d.w.run(0.4);
    d.w.shot("table-removed");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent().pop().unwrap();
    assert!(!sent.html.as_ref().unwrap().contains("Big news") && !sent.text.as_ref().unwrap().contains("wrote:"), "{sent:?}");
}

/// Ctrl+A is all of it, the mail that's answered, too; and what's deleted isn't sent.
#[test]
fn all_of_it() {
    let mut d = desk("quoteall", |s| drop(s.page("Ron <ron@x.com>", "Plan", ASK, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.open("Plan");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Fine");
    d.w.key("ctrl+A");
    let c = d.compose();
    assert!(c.body.ends_with("\n\nCheers") && c.ui.sel == (0, c.body.chars().count()), "{:?} {:?}", c.body, c.ui.sel);
    d.w.shot("all-selected");
    d.w.key("Delete");
    assert_eq!((d.compose().body.as_str(), d.compose().rich.end), ("", 0));
    d.w.key("ctrl+Z");
    assert!(d.compose().body.ends_with("\n\nCheers"));
    d.w.key("ctrl+Y");
    d.w.write("New start");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent().remove(0);
    assert_eq!((sent.text.as_deref().map(str::trim), sent.html.as_deref()), (Some("New start"), Some("<div dir=\"auto\"><div>New start</div></div>")));
    // only the quote: from its first line to its end
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Short");
    d.unfold();
    let c = d.compose();
    let (from, id) = (c.body[..c.body.find("On ").unwrap()].chars().count(), c.ui.body_id.unwrap());
    let end = c.body.chars().count();
    crate::people::select(&d.w.ctx, id, (from, end));
    d.w.run(0.0);
    d.w.key("Backspace");
    // (what's typed there now is one's own)
    d.w.write("and sweet");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent().pop().unwrap();
    assert!(!sent.html.as_ref().unwrap().contains("gmail_quote") && sent.html.as_ref().unwrap().contains("<div>and sweet</div>"), "{:?}", sent.html);
}

/// Hebrew: the line next to the quote is on the right, and answers go in between just the same.
#[test]
fn hebrew() {
    let ask = "<div dir=rtl>שלום דנה,<div>מתי נפגשים? ב-20:00?</div><div>ואיפה?</div></div>";
    let mut d = desk("quotehebrew", |s| drop(s.page("Ron <ron@x.com>", "פגישה", ask, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.open("פגישה");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("היי רון");
    d.unfold();
    let c = d.compose();
    let k = c.body[..c.body.find("ב-20:00?").unwrap()].chars().count() + 8;
    let id = c.ui.body_id.unwrap();
    crate::people::select(&d.w.ctx, id, (k, k));
    d.w.run(0.0);
    d.w.key("Enter");
    d.w.write("כן, מצוין");
    d.w.shot("hebrew-lines");
    d.w.key("ctrl+Enter");
    d.gone();
    let html = d.sent()[0].html.clone().unwrap();
    assert!(html.contains("</blockquote></div><div dir=\"rtl\">כן, מצוין</div><div class=\"gmail_quote gmail_quote_container\"><blockquote class=\"gmail_quote\" style=\"margin:0px 0.8ex 0px 0px"), "{html}");
    d.w.run(1.0);
    d.w.shot("hebrew-lines-sent");
}

/// A quote made by hand, the way Gmail's help tells: what's quoted, then Enter and the answer.
#[test]
fn quoted_by_hand() {
    let mut d = desk("quotehand", |s| mails(s, 1), |s| s.undo_send = 0);
    d.write_to("ron@x.com", "By hand");
    d.w.key("ctrl+shift+Num9");
    d.w.paste("first line\nsecond line");
    d.w.key("Enter");
    d.w.write("my answer");
    d.w.shot("by-hand");
    let html = d.compose().html();
    assert!(html.contains("<div>first line</div><div>second line</div></blockquote><div>my answer</div>"), "{html}");
    // the same key takes it off again
    d.mark("second");
    d.w.key("ctrl+shift+Num9");
    assert!(d.compose().html().contains("<div>first line</div></blockquote><div>second line</div><div>my answer</div>"), "{}", d.compose().html());
}

/// Without any formatting: with ">" before the lines.
#[test]
fn as_plain_text() {
    let mut d = desk("quoteplain", |s| drop(s.page("Ron <ron@x.com>", "Plan", ASK, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.open("Plan");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Hi");
    d.unfold();
    d.hit(icon::MORE_V);
    d.w.tap("Plain text mode");
    d.w.run(0.5);
    d.w.shot("plain-quote");
    assert!(d.compose().body.starts_with("Hi\n\nOn ") && d.compose().body.ends_with("wrote:\n> Shall we meet at eight?\n> Which place do you like?\n>\n> Cheers"), "{:?}", d.compose().body);
    d.at_end_of("meet");
    d.w.key("Enter");
    d.w.write("Yes");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent().remove(0);
    assert!(sent.html.is_none() && sent.text.as_ref().unwrap().replace("\r\n", "\n").contains("> Shall we meet at eight?\nYes\n> Which place"), "{sent:?}");
}
