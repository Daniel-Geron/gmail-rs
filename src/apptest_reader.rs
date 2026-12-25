//! More of the whole app against the stand-in (see apptest.rs): every button and menu item of an
//! open conversation.

use crate::app::Popup;
use crate::apptest::{Desk, desk, mails};
use crate::apptest_menus::label;
use crate::fake::Trouble;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{Pos2, pos2, vec2};

impl Desk {
    /// An icon in the page, the first one below `y`.
    pub(crate) fn icon_below(&self, ic: &str, y: f32) -> Pos2 {
        let mut all: Vec<_> = self.w.seen().into_iter().filter(|t| t.0 == ic && t.1.left() > 256.0 && t.1.top() > y).collect();
        all.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        all.first().unwrap_or_else(|| panic!("no {ic:?} below {y}: {:?}", self.w.texts())).1.center()
    }

    fn then(&mut self) -> String {
        self.w.run(0.4);
        let said = self.w.toast();
        self.calm();
        said
    }

    /// The labels of each message of a conversation.
    fn each(&self, subject: &str) -> Vec<String> {
        self.labels(subject).split('|').map(String::from).collect()
    }
}

#[test]
fn around_an_open_mail() {
    let mut d = desk(
        "around",
        |s| {
            mails(s, 5);
            label(s, "Label_5", "Work");
            let m = s.mail_from("Ron <ron@x.com>", "Talk", "Text one.", None, &["INBOX", "Label_5"], 400);
            for k in 2..=6 {
                s.mail_from(if k % 2 == 0 { "Noa <noa@x.com>" } else { "Ron <ron@x.com>" }, "Re: Talk", &format!("Text {k}."), Some(&m.thread), &["INBOX"], 400 - k);
            }
            s.mail_from("Lea <lea@x.com>", "", "No subject here", None, &["INBOX"], 500);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.open("Subject 1 ");
    assert!(d.w.sees("2 of 7"), "{:?}", d.w.texts());
    let (left, right) = (d.icon_below(icon::LEFT, 60.0), d.icon_below(icon::RIGHT, 60.0));
    d.w.click(right);
    d.then();
    assert!(d.w.sees("Text of mail 2.") && d.w.sees("3 of 7"));
    d.w.click(left);
    d.then();
    d.w.click(left);
    d.then();
    assert!(d.w.sees("Text of mail 0.") && d.w.sees("1 of 7"));
    // (there's nothing newer)
    d.w.click(left);
    d.then();
    assert!(d.w.sees("Text of mail 0."));
    // reply, from the message's own button
    let reply = d.icon_below(icon::REPLY, 170.0);
    d.w.click(reply);
    d.w.run(0.5);
    assert_eq!(d.app().composes[0].to.list[0].email, "p0@x.com");
    d.w.app.composes.clear();
    // the star of the message
    let star = d.icon_below(icon::STAR, 170.0);
    d.w.click(star);
    d.then();
    assert_eq!(d.labels("Subject 0"), "INBOX,STARRED");
    let star = d.icon_below(icon::STAR_FILL, 170.0);
    d.w.click(star);
    d.then();
    assert_eq!(d.labels("Subject 0"), "INBOX");
    // the arrow back
    let back = d.w.at(icon::BACK);
    d.w.click(back);
    d.then();
    assert!(d.app().open.is_none());
    // a mail without a subject
    d.w.tap("(no subject)");
    d.then();
    assert!(d.w.find("(no subject)").is_some_and(|r| r.top() < 170.0) && d.w.sees("No subject here"));
    d.w.press('u');
    d.w.run(1.2);
    // a long conversation: the middle of it is folded
    d.open("Talk");
    assert!(!d.w.sees("Text 3."), "{:?}", d.w.texts());
    d.w.shot("talk-folded");
    let fold = d.w.seen().into_iter().find(|t| t.0 == "3" && t.1.left() > 256.0 && t.1.left() < 330.0).unwrap_or_else(|| panic!("{:?}", d.w.seen())).1.center();
    d.w.click(fold);
    d.w.run(0.5);
    assert!(d.w.sees("Text 3.") && d.w.sees("Text 5."));
    // one opened by a click on it, and closed again
    let y = d.w.at("Text 3.").y;
    d.w.click(pos2(700.0, y));
    d.w.run(0.5);
    assert_eq!(d.app().expanded.len(), 2);
    let head = d.w.seen().into_iter().filter(|t| t.0 == "Ron" && t.1.top() < y).next_back().unwrap().1.center();
    d.w.click(head + vec2(300.0, 0.0));
    d.w.run(0.5);
    assert_eq!(d.app().expanded.len(), 1, "{:?}", d.app().expanded);
    // all of them, and only the last one again
    let all = d.w.at(icon::UNFOLD_ALL);
    d.w.click(all);
    d.w.run(0.5);
    assert_eq!(d.app().expanded.len(), 6);
    let none = d.w.at(icon::FOLD_ALL);
    d.w.click(none);
    d.w.run(0.5);
    assert_eq!(d.app().expanded.len(), 1);
    // its labels: there, and off
    let chip = d.w.seen().into_iter().find(|t| t.0 == "Work" && t.1.left() > 256.0 && t.1.top() < 170.0).expect("the label's chip").1;
    d.w.click(chip.center());
    d.then();
    assert_eq!(d.app().folder, Folder::Label("Label_5".into()));
    d.go(Folder::Inbox);
    d.open("Talk");
    let off = |d: &Desk, name: &str| {
        let r = d.w.seen().into_iter().find(|t| t.0 == name && t.1.left() > 256.0 && t.1.top() < 170.0).expect("the label's chip").1;
        d.w.seen().into_iter().filter(|t| (t.1.center().y - r.center().y).abs() < 8.0 && t.1.left() > r.right() - 2.0).min_by(|a, b| a.1.left().total_cmp(&b.1.left())).unwrap().1.center()
    };
    let x = off(&d, "Work");
    d.w.click(x);
    assert_eq!(d.then(), "Conversation removed from \"Work\".");
    assert_eq!(d.each("Talk")[0], "INBOX");
    let x = off(&d, "Inbox");
    d.w.click(x);
    assert_eq!(d.then(), "Conversation archived.");
    assert!(d.each("Talk").iter().all(|l| l.is_empty()) && d.app().open.is_none(), "{:?}", d.each("Talk"));
}

/// The menu of one message, item by item.
#[test]
fn a_message_s_menu() {
    let mut d = desk(
        "msgmenu",
        |s| {
            let raw = |from: &str, to: &str, re: &str, text: &str, n: i64| format!("From: {from}\r\nTo: {to}\r\nCc: Lea <lea@x.com>\r\nSubject: {re}Plans\r\nMessage-ID: <p{n}@x.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}");
            let me = format!("Dana Levi <{}>", s.me);
            let at = s.clock();
            let m = s.put(&raw("Ron <ron@x.com>", &me, "", "Plan one.", 1), None, &["INBOX"], at - 300_000);
            s.put(&raw("Noa <noa@x.com>", &me, "Re: ", "Plan two.", 2), Some(&m.thread), &["INBOX"], at - 200_000);
            s.put(&raw(&me, "Ron <ron@x.com>", "Re: ", "Plan three.", 3), Some(&m.thread), &["SENT"], at - 100_000);
            mails(s, 3);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.open("Plans");
    let all = d.w.at(icon::UNFOLD_ALL);
    d.w.click(all);
    d.w.run(0.5);
    let to = |d: &Desk| {
        let c = &d.app().composes[0];
        let list = |p: &crate::compose::People| p.list.iter().map(|a| a.email.clone()).collect::<Vec<_>>().join(",");
        format!("{:?} {} cc {}", c.kind, list(&c.to), list(&c.cc))
    };
    for (item, what) in [("Reply", "Reply noa@x.com cc "), ("Reply to all", "ReplyAll noa@x.com cc lea@x.com"), ("Forward", "Forward  cc ")] {
        d.message_menu("Plan two.", item);
        assert!(d.w.until(5.0, |a| !a.composes.is_empty()), "{item}");
        assert_eq!(to(&d), what, "{item}");
        d.w.app.composes.clear();
        d.w.run(1.2);
        d.calm();
    }
    // from here on it's unread, and closed
    d.message_menu("Plan two.", "Mark unread from here");
    d.then();
    assert_eq!((d.each("Plans"), d.app().open.is_none()), (vec!["INBOX".to_string(), "INBOX,UNREAD".into(), "SENT,UNREAD".into()], true));
    d.open("Plans");
    let all = d.w.at(icon::UNFOLD_ALL);
    d.w.click(all);
    d.w.run(0.5);
    d.message_menu("Plan two.", "Filter messages like this");
    d.w.run(0.4);
    assert!(matches!(&d.app().popup, Some(Popup::Filter(f)) if f.c.from == "noa@x.com"));
    d.w.key("Escape");
    d.w.run(1.2);
    // whoever it's from: only others can be blocked or reported
    let p = d.w.at("Plan three.");
    let menu = d.w.seen().into_iter().filter(|t| t.0 == icon::MORE_V && t.1.left() > 1200.0 && t.1.top() > 130.0 && t.1.top() < p.y).next_back().unwrap().1.center();
    d.w.click(menu);
    d.w.run(0.4);
    assert!(d.w.sees("Download message") && !d.w.sees("Block") && !d.w.sees("Report spam"), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(1.2);
    d.message_menu("Plan two.", "Block \"Noa\"");
    d.w.run(0.4);
    d.w.shot("block");
    assert!(d.w.sees("Block this email address") && d.w.sees("Future messages from \"Noa\" (noa@x.com) will be marked as spam."), "{:?}", d.w.texts());
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert!(!d.app().local.is_blocked(&d.me, "noa@x.com"));
    d.message_menu("Plan two.", "Print");
    d.w.run(0.4);
    d.calm();
    assert_eq!(d.w.said(), "Opened in your browser for printing.");
    let page = std::fs::read_to_string(d.w.launched("Plans.html")).unwrap();
    assert!(page.contains("Plan two.") && !page.contains("Plan one."));
    d.message_menu("Plan two.", "Show original");
    d.w.run(0.4);
    d.calm();
    assert_eq!(d.w.said(), "Opened the original in your browser.");
    let id = d.app().shown_now().unwrap().messages[1].id.clone();
    let page = std::fs::read_to_string(d.w.launched(&format!("Original message {id}"))).unwrap();
    for want in ["<td>Message ID</td><td><bdi>&lt;p2@x.com&gt;</bdi></td>", "<td>From:</td><td><bdi>Noa &lt;noa@x.com&gt;</bdi></td>", "Message-ID: &lt;p2@x.com&gt;", "Plan two."] {
        assert!(page.contains(want), "{want}\n{page}");
    }
    // one that can't be had
    d.g.trouble("format=raw", &[Trouble::Status(404, "Requested entity was not found.")]);
    d.message_menu("Plan two.", "Show original");
    d.w.run(0.4);
    d.calm();
    assert!(d.w.said().starts_with("Couldn't get the original."), "{:?}", d.w.said());
    d.message_menu("Plan two.", "Find emails from Noa");
    d.then();
    assert_eq!((d.app().search.as_str(), d.rows()), ("from:noa@x.com", vec!["Plans".to_string()]));
    // all of it into Spam, from there
    d.go(Folder::Inbox);
    d.open("Plans");
    d.message_menu("Plan three.", "Reply");
    d.w.run(0.4);
    assert_eq!(d.app().composes[0].to.list[0].email, "ron@x.com", "an answer to one's own mail goes to the others");
    d.w.app.composes.clear();
    d.w.run(1.2);
    let all = d.w.at(icon::UNFOLD_ALL);
    d.w.click(all);
    d.w.run(0.5);
    d.message_menu("Plan two.", "Report spam");
    assert_eq!(d.then(), "Conversation marked as spam.");
    assert!(d.each("Plans").iter().all(|l| l.contains("SPAM") && !l.contains("INBOX")), "{:?}", d.each("Plans"));
}

/// A click on who it's from.
#[test]
fn who_sent_it() {
    let mut d = desk("who", |s| mails(s, 3), |_| {});
    d.open("Subject 1 ");
    let card = |d: &mut Desk| {
        let name = d.w.seen().into_iter().find(|t| t.0 == "Person 1" && t.1.top() > 170.0).unwrap().1.center();
        d.w.click(name);
        d.w.run(0.4);
    };
    card(&mut d);
    d.w.shot("card");
    d.w.tap("Copy address");
    assert_eq!((d.then().as_str(), d.w.copied.as_str()), ("Copied p1@x.com.", "p1@x.com"));
    card(&mut d);
    d.w.tap("Send email");
    d.w.run(0.6);
    assert_eq!(d.app().composes[0].to.list[0].email, "p1@x.com");
    d.w.app.composes.clear();
    d.w.run(1.2);
    card(&mut d);
    d.w.tap("Their emails");
    d.then();
    assert_eq!((d.app().search.as_str(), d.rows()), ("from:p1@x.com", vec!["Subject 1".to_string()]));
}

/// A code to sign in with is copied by one click.
#[test]
fn a_code_to_copy() {
    let mut d = desk("code", |s| drop(s.mail_from("Bank <no-reply@bank.com>", "Your verification code", "Your verification code is 482913. It's good for 10 minutes.", None, &["INBOX"], 1)), |_| {});
    d.open("Your verification code ");
    d.w.shot("code");
    d.w.tap("Copy code 482913");
    assert_eq!((d.then().as_str(), d.w.copied.as_str()), ("Code 482913 copied.", "482913"));
}

/// Pictures from the web: asked for once, always for this sender, and never by itself in Spam.
#[test]
fn pictures_from_the_web() {
    let mut d = desk(
        "webpics",
        |_| {},
        |s| s.images = false,
    );
    let url = d.g.url.clone();
    {
        let mut g = d.g.now();
        let (me, at) = (g.me.clone(), g.clock());
        let raw = |from: &str, n: i64| format!("From: {from}\r\nTo: {me}\r\nSubject: News {n}\r\nMessage-ID: <n{n}@x.com>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hello {n}</p><img src=\"{url}/pic{n}.png\" width=\"40\" height=\"40\">");
        for n in 1..=3 {
            g.put(&raw("Shop <shop@x.com>", n), None, &["INBOX"], at - n * 60_000);
        }
        g.put(&raw("Spammer <sp@x.com>", 4), None, &["SPAM"], at);
        g.put(&raw("Shop <shop@x.com>", 5), None, &["SPAM"], at);
    }
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    let asked = |d: &Desk, n: i64| d.g.asked(&format!("GET /pic{n}.png"));
    d.open("News 1 ");
    d.w.run(1.0);
    d.w.shot("webpics");
    assert!(d.w.sees("Images are not displayed.") && asked(&d, 1) == 0);
    d.w.tap("Display images below");
    d.then();
    assert!(asked(&d, 1) == 1 && !d.w.sees("Images are not displayed."));
    // only this mail's
    d.w.press('j');
    d.then();
    assert!(d.w.sees("Hello 2") && d.w.sees("Images are not displayed.") && asked(&d, 2) == 0);
    d.w.tap("Always display images from shop@x.com");
    d.then();
    assert!(asked(&d, 2) == 1 && d.app().s.images_from == ["shop@x.com"]);
    d.w.press('j');
    d.then();
    assert!(d.w.sees("Hello 3") && asked(&d, 3) == 1 && !d.w.sees("Images are not displayed."));
    // and no more
    d.w.tap("to me");
    d.w.run(0.4);
    d.w.shot("webpics-details");
    d.w.tap("Don't display from now on");
    d.then();
    assert!(d.app().s.images_from.is_empty());
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.w.sees("Images are not displayed."));
    // in Spam it always asks
    d.w.app.s.images = true;
    d.w.app.s.images_from = vec!["shop@x.com".into()];
    d.go(Folder::Label(SPAM.into()));
    for (n, first) in [(4, true), (5, false)] {
        d.open(&format!("News {n} "));
        d.w.run(1.0);
        assert!(d.w.sees("Images are not displayed.") && !d.w.sees("Always display images") && asked(&d, n) == 0, "{n}");
        assert!(d.w.sees("This message is in Spam."), "{:?}", d.w.texts());
        d.w.shot("webpics-spam");
        if first {
            d.w.press('u');
            d.w.run(1.2);
        }
    }
    d.w.tap("Report not spam");
    assert_eq!(d.then(), "Conversation moved to Inbox.");
    assert_eq!(d.labels("News 5"), "INBOX");
}

/// A conversation opens with its unread messages unfolded, at the first of them. Nothing moves when
/// Gmail's answer comes: what's clicked on is where it was.
#[test]
fn opened_at_what_is_unread() {
    let mut ids = vec![];
    let long = |what: &str| (0..40).map(|k| format!("{what}, line {k}.")).collect::<Vec<_>>().join("\r\n");
    let mut talk = String::new();
    let mut d = desk(
        "unfold",
        |s| {
            mails(s, 3);
            let first = s.mail_from("Ron <ron@x.com>", "Talk", &long("One"), None, &["INBOX"], 50);
            (talk, ids) = (first.thread.clone(), vec![first.id.clone()]);
            for (k, name) in ["Two", "Three", "Four", "Five"].iter().enumerate() {
                let labels: &[&str] = if k == 1 || k == 3 { &["INBOX", "UNREAD"] } else { &["INBOX"] };
                ids.push(s.mail_from("Ron <ron@x.com>", "Re: Talk", &long(name), Some(&first.thread), labels, 40 - k as i64).id);
            }
        },
        |_| {},
    );
    let open = |d: &Desk, ids: &[String]| ids.iter().enumerate().filter(|(_, m)| d.app().expanded.contains(*m)).map(|m| m.0).collect::<Vec<_>>();
    d.open("Talk");
    d.w.shot("unfolded");
    assert_eq!(open(&d, &ids), [2, 4], "the unread ones");
    assert_eq!(d.labels("Talk"), "INBOX|INBOX|INBOX|INBOX|INBOX");
    let top = |d: &Desk, line: &str| d.w.find(line).map(|r| r.top());
    let there = top(&d, "Three, line 0.").unwrap();
    assert!((170.0..200.0).contains(&there), "it's at the first of them: {there}");

    // opened again, from what's here: the newest is unfolded, and stays where it is from the start
    d.w.press('u');
    d.w.run(1.2);
    d.g.now().lag = std::time::Duration::from_millis(400);
    d.w.tap("Talk");
    let mut at = vec![];
    for _ in 0..50 {
        d.w.run(0.0);
        at.extend(top(&d, "Five, line 0."));
    }
    d.g.now().lag = Default::default();
    d.calm();
    at.dedup();
    assert_eq!((open(&d, &ids), at.len()), (vec![4], 1), "{at:?}");
    assert!((170.0..200.0).contains(&at[0]), "{at:?}");

    // there's an answer since then: the conversation as it's known, and it when it comes
    d.w.press('u');
    d.w.run(1.2);
    ids.push(d.g.now().mail_from("Ron <ron@x.com>", "Re: Talk", &long("Six"), Some(&talk), &["INBOX", "UNREAD"], 0).id);
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    d.g.now().lag = std::time::Duration::from_millis(400);
    d.w.tap("Talk");
    d.w.run(0.5);
    d.w.shot("unfolded-before");
    assert_eq!(open(&d, &ids), Vec::<usize>::new());
    let before = d.w.find("Talk").unwrap().top();
    assert!(d.w.until(10.0, |a| a.expanded.contains(&ids[5])));
    d.g.now().lag = Default::default();
    d.calm();
    d.w.shot("unfolded-after");
    assert_eq!(open(&d, &ids), [5]);
    let there = top(&d, "Six, line 0.").unwrap();
    assert!((170.0..200.0).contains(&there) && before > 100.0, "{there} {before}");

    // folded by hand: that's how it stays when something comes
    d.w.app.expand_all(true);
    d.w.run(0.4);
    assert_eq!(open(&d, &ids).len(), 6);
    d.w.wheel(5000.0);
    let head = d.w.seen().into_iter().find(|t| t.0 == "Ron" && t.1.left() > 256.0).unwrap().1.center();
    d.w.click(head + vec2(300.0, 0.0));
    d.w.run(0.4);
    assert_eq!(open(&d, &ids), [1, 2, 3, 4, 5]);
    ids.push(d.g.now().mail_from("Ron <ron@x.com>", "Re: Talk", "Short one", Some(&talk), &["INBOX", "UNREAD"], 0).id);
    assert!(d.w.until(20.0, |a| a.expanded.contains(&ids[6])));
    d.calm();
    assert_eq!(open(&d, &ids), [1, 2, 3, 4, 5, 6]);
}

/// The text of a mail: marked with the mouse and copied with its looks, in both directions.
#[test]
fn the_text_of_a_mail() {
    let html = "<p>First line of the letter, <b>bold words</b> and <a href='https://x.com/l'>a link here</a>.</p>\
        <p dir='rtl'>\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5de}\u{5d0}\u{5d9}\u{5d4}, \u{5e0}\u{5e4}\u{5d2}\u{5e9} \u{5d1}\u{5e9}\u{5e2}\u{5d4} 17:30 \u{5dc}\u{5d9}\u{5d3} <a href='https://x.com/h'>\u{5d4}\u{5db}\u{5e0}\u{5d9}\u{5e1}\u{5d4}</a> \u{5e9}\u{5dc} \u{5d4}\u{5d2}\u{5df}</p>\
        <table><tr><td>Upper left</td><td>Upper right</td></tr><tr><td>Lower left</td><td>Lower right</td></tr></table>\
        <ul><li>Point one</li><li>Point two</li></ul><p style='margin-top:40px'>Last line</p>";
    let mut d = desk(
        "words",
        |s| {
            mails(s, 3);
            s.page("Ron <ron@x.com>", "The letter", html, &["INBOX"], 0);
        },
        |_| {},
    );
    d.open("The letter");
    let copy = |d: &mut Desk| {
        d.w.copied.clear();
        d.w.key("ctrl+C");
        (d.w.copied.clone(), d.w.ctx.data(|m| m.get_temp::<String>(crate::sys::copied().with("html"))).unwrap_or_default())
    };
    // from the edge of one word to that of another
    let line = d.w.find("First line of the letter,").unwrap();
    let (left, y) = (line.left() + 1.0, line.center().y);
    let to = d.w.word("bold words");
    d.w.drag(pos2(left, y), to);
    d.w.shot("marked");
    let (plain, looks) = copy(&mut d);
    assert!(plain == "First line of the letter, bold" || plain == "First line of the letter, bold ", "{plain:?}");
    assert!(looks.starts_with("<div>First line of the letter, <b>bold") || looks.contains(">First line of the letter, </span><span style="), "{looks}");
    // a word, the whole paragraph, and further with Shift
    let word = d.w.word("letter");
    d.w.double_click(word);
    assert_eq!(copy(&mut d).0, "letter");
    d.w.clicks(word, 3);
    assert_eq!(copy(&mut d).0, "First line of the letter, bold words and a link here.");
    d.w.run(1.0);
    d.w.click(pos2(left, y));
    d.w.click_with(d.w.word("words") + vec2(40.0, 0.0), egui::Modifiers::SHIFT);
    assert!(copy(&mut d).0.starts_with("First line of the letter, bold words"));
    // a click anywhere else: nothing's marked, and Ctrl+C is left alone
    d.w.run(1.0);
    d.w.click(pos2(left + 300.0, y));
    assert_eq!(copy(&mut d).0, "");

    // Hebrew begins at the right
    let word = "\u{5de}\u{5d0}\u{5d9}\u{5d4}";
    // (where a word is comes from the letters' numbers: they aren't drawn in the order they're read)
    let place = |d: &Desk, w: &str| {
        let body = d.app().bodies.values().next().unwrap();
        let laid = &body.laid.as_ref().unwrap().1;
        let line = laid.lines().find(|t| t.text.contains(w)).unwrap().clone();
        let from = line.start + line.text[..line.text.find(w).unwrap()].chars().count();
        let r = line.marks(&(from..from + w.chars().count()))[0];
        // (how far the body is from its own beginning)
        let first = laid.lines().next().unwrap().rect;
        let there = d.w.find("First line of the letter,").unwrap();
        r.translate(pos2(there.left(), there.top()) - first.left_top())
    };
    let (first, time) = (place(&d, "\u{5e9}\u{5dc}\u{5d5}\u{5dd}"), place(&d, "17:30"));
    assert!(first.left() > time.right(), "{first:?} {time:?}");
    d.w.drag(first.right_center() - vec2(1.0, 0.0), time.right_center() + vec2(1.0, 0.0));
    d.w.shot("marked-hebrew");
    let (plain, looks) = copy(&mut d);
    assert_eq!(plain.trim_end(), "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5de}\u{5d0}\u{5d9}\u{5d4}, \u{5e0}\u{5e4}\u{5d2}\u{5e9} \u{5d1}\u{5e9}\u{5e2}\u{5d4}");
    assert!(looks.starts_with("<div dir=\"rtl\">"), "{looks}");
    d.w.double_click(place(&d, word).center());
    assert_eq!(copy(&mut d).0, word);
    // its link is where its words are, and only there
    let link = place(&d, "\u{5d4}\u{5db}\u{5e0}\u{5d9}\u{5e1}\u{5d4}");
    d.w.run(1.0);
    d.w.click(place(&d, "\u{5dc}\u{5d9}\u{5d3}").center());
    assert_eq!(d.w.launched("https://x.com/h"), "");
    d.w.run(1.0);
    d.w.click(link.center());
    assert_eq!(d.w.launched("https://x.com/h"), "https://x.com/h");

    // everything, the way it's read
    d.w.run(1.0);
    d.w.click(pos2(left + 300.0, d.w.find("Last line").unwrap().center().y));
    d.w.key("ctrl+A");
    d.w.shot("marked-all");
    let (plain, looks) = copy(&mut d);
    let lines: Vec<&str> = plain.split('\n').collect();
    assert_eq!(lines[0], "First line of the letter, bold words and a link here.");
    assert!(plain.contains("Upper left\tUpper right\nLower left\tLower right\n"), "{plain:?}");
    assert!(plain.contains("Point one\nPoint two\n\nLast line"), "{plain:?}");
    assert!(looks.contains("<a href=\"https://x.com/l\">") && looks.contains("<b>bold words</b>"), "{looks}");
    // and with the menu
    d.w.copied.clear();
    d.w.right_click(word_at(&d, "Last line"));
    d.w.run(0.4);
    d.w.shot("marked-menu");
    d.w.tap("Copy");
    assert_eq!(d.w.copied, plain);
}

fn word_at(d: &Desk, w: &str) -> egui::Pos2 {
    d.w.find(w).unwrap().center()
}

/// A table that can't get narrower goes sideways, and nothing else does.
#[test]
fn wider_than_the_window() {
    let row = |what: &str| (1..=16).map(|k| format!("<td nowrap style='padding:4px 10px'>{what} column {k:02}</td>")).collect::<String>();
    let html = format!("<p>Before the table</p><table border=1 cellspacing=0><tr>{}</tr><tr>{}</tr></table><p><a href='https://x.com/after'>After it</a></p>{}", row("Head"), row("Value"), "<p>And more</p>".repeat(40));
    let mut d = desk(
        "sideways",
        |s| {
            mails(s, 3);
            s.page("Ron <ron@x.com>", "The numbers", &html, &["INBOX"], 0);
        },
        |_| {},
    );
    d.open("The numbers");
    d.w.shot("wide-mail");
    let at = |d: &Desk, t: &str| d.w.find(t).map(|r| r.left_top());
    let (subject, first) = (at(&d, "The numbers").unwrap(), at(&d, "Head column 01").unwrap());
    assert!(at(&d, "Head column 16").is_none(), "out of sight");
    // the wheel with Shift, or one that goes sideways
    d.w.hover(first + vec2(200.0, 5.0));
    d.w.scroll(vec2(0.0, -300.0), egui::Modifiers::SHIFT);
    d.w.run(0.6);
    let now = d.w.at("Head column 04");
    d.w.shot("wide-mail-moved");
    assert!(at(&d, "Head column 01").is_none() && at(&d, "The numbers") == Some(subject), "only the mail moves");
    d.w.scroll(vec2(-5000.0, 0.0), egui::Modifiers::NONE);
    d.w.run(0.6);
    let last = d.w.find("Value column 16").unwrap();
    assert!(last.right() < 1400.0 - 16.0 - 30.0, "{last:?}");
    assert!(now.x < last.left());
    // ... and the usual one scrolls the conversation
    d.w.wheel(-60.0);
    d.w.run(0.6);
    assert!(at(&d, "The numbers").is_none_or(|p| p.y < subject.y - 40.0), "{:?}", at(&d, "The numbers"));
    d.w.scroll(vec2(5000.0, 0.0), egui::Modifiers::NONE);
    d.w.run(0.6);
    d.w.tap("After it");
    assert_eq!(d.w.launched("https://x.com/after"), "https://x.com/after");
    // the bar under it can be dragged
    d.w.wheel(-5000.0);
    d.w.run(0.6);
    d.w.shot("wide-mail-end");
}

/// The "•••" of the open message, on the screen.
fn dots(d: &Desk) -> egui::Rect {
    let body = d.app().bodies.values().find(|b| b.laid.is_some()).unwrap();
    let laid = &body.laid.as_ref().unwrap().1;
    let first = laid.lines().next().unwrap();
    let there = d.w.find(first.text.trim()).unwrap();
    let pill = laid.items.iter().find_map(|i| if let crate::layout::Item::Quote { rect, .. } = i { Some(*rect) } else { None }).unwrap();
    pill.translate(there.left_top() - first.rect.left_top())
}

/// What's quoted is folded away, and comes out with "•••".
#[test]
fn what_is_quoted() {
    let html = "<div dir=ltr>Yes, at eight.</div><br><div class='gmail_quote gmail_quote_container'><div dir=ltr class=gmail_attr>On Mon, Dana wrote:<br></div>\
        <blockquote class=gmail_quote style='margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex'><div dir=ltr>Shall we meet?</div></blockquote></div>";
    let mut d = desk(
        "quoted",
        |s| {
            mails(s, 3);
            s.page("Ron <ron@x.com>", "Tonight", html, &["INBOX"], 0);
        },
        |_| {},
    );
    d.open("Tonight");
    assert!(d.w.sees("Yes, at eight.") && !d.w.sees("Shall we meet?") && !d.w.sees("Dana wrote:"));
    let at = dots(&d).center();
    d.w.hover(at);
    d.w.run(1.2);
    d.w.shot("quote-folded");
    assert!(d.w.sees("Show trimmed content"), "{:?}", d.w.texts());
    d.w.click(at);
    d.w.run(0.3);
    assert!(d.w.sees("Shall we meet?") && d.w.sees("Dana wrote:"));
    d.w.hover(at + vec2(0.0, 300.0));
    d.w.hover(at);
    d.w.run(1.2);
    d.w.shot("quote-out");
    assert!(d.w.sees("Hide expanded content"), "{:?}", d.w.texts());
    d.w.click(at);
    d.w.run(0.3);
    assert!(!d.w.sees("Shall we meet?"));
    // it's all in the answer anyway
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("Fine");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = &d.sent()[0];
    let html = sent.html.clone().unwrap();
    assert!(html.contains("Shall we meet?") && html.contains("Yes, at eight.") && html.find("Fine") < html.find("Yes, at eight."), "{html}");
    assert!(sent.text.as_ref().unwrap().contains("\n> Yes, at eight.") && sent.text.as_ref().unwrap().contains("Shall we meet?"), "{:?}", sent.text);
}

/// Nobody's answer hides behind "•••": not one under a quote, not one between its lines, and
/// not a mail that was forwarded.
#[test]
fn answers_and_forwarded_mails_are_seen() {
    let quote = |s: &str| format!("<blockquote class=gmail_quote style='margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex'><div dir=ltr>{s}</div></blockquote>");
    let head = "<div dir=ltr class=gmail_attr>On Mon, 21 Dec 2026 at 10:00, Dana &lt;dana@x.com&gt; wrote:<br></div>";
    let under = format!("<div class='moz-cite-prefix'>On Mon, 21 Dec 2026 at 10:00, Dana wrote:<br></div><blockquote type=cite>Shall we meet at eight?</blockquote><p>Yes, eight is fine.</p>");
    let between = format!("<div class=gmail_quote>{head}{}<div>Yes, eight is fine.</div>{}<div>The one by the river.</div>{}</div>", quote("Shall we meet at eight?"), quote("Which place?"), quote("Bye,<br>Dana"));
    let forward = format!("<div dir=ltr>Have a look<br><br><div class='gmail_quote gmail_quote_container'><div dir=ltr class=gmail_attr>---------- Forwarded message ---------<br>From: <b>Dana</b><br>Subject: Tonight<br></div><br><div dir=ltr>The table is ours at eight.</div><div class=gmail_quote>{head}{}</div></div></div>", quote("Any news?"));
    let hebrew = "כן, בשמונה.\n\nבתאריך יום ב׳, 21 בדצמ׳ 2026 ב-10:00 מאת Dana \u{200e}<dana@x.com>\u{200e}:\n> נפגשים בשמונה?\n> דנה";
    let mut d = desk(
        "answers-seen",
        |s| {
            s.page("Ron <ron@x.com>", "Re: Under", &under, &["INBOX"], 4);
            s.page("Ron <ron@x.com>", "Re: Between", &between, &["INBOX"], 3);
            s.page("Ron <ron@x.com>", "Fwd: Tonight", &forward, &["INBOX"], 2);
            s.mail_from("Ron <ron@x.com>", "Re: ערב", hebrew, None, &["INBOX"], 1);
        },
        |_| {},
    );
    let pills = |d: &Desk| d.app().bodies.values().filter_map(|b| b.laid.as_ref()).last().unwrap().1.items.iter().filter(|i| matches!(i, crate::layout::Item::Quote { .. })).count();
    let mut look = |subject: &str, seen: &[&str], hidden: &[&str], shot: &str| {
        d.w.app.bodies.clear();
        d.open(subject);
        d.w.shot(shot);
        assert!(seen.iter().all(|s| d.w.sees(s)) && !hidden.iter().any(|s| d.w.sees(s)), "{subject}: {:?}", d.w.texts());
        assert_eq!(pills(&d), usize::from(!hidden.is_empty()), "{subject}");
        if !hidden.is_empty() {
            let at = dots(&d).center();
            d.w.click(at);
            d.w.run(0.4);
            d.w.shot(&format!("{shot}-out"));
            assert!(seen.iter().chain(hidden).all(|s| d.w.sees(s)), "{subject}: {:?}", d.w.texts());
        }
        d.w.press('u');
        d.w.run(1.0);
    };
    look("Under", &["Yes, eight is fine."], &["Shall we meet at eight?", "Dana wrote:"], "answer-under");
    look("Between", &["Dana <dana@x.com> wrote:", "Shall we meet at eight?", "Yes, eight is fine.", "Which place?", "The one by the river."], &["Bye,"], "answer-between");
    look("Tonight", &["Have a look", "Forwarded message", "The table is ours at eight.", "Any news?"], &[], "forward-seen");
    look("ערב", &["כן, בשמונה."], &["נפגשים בשמונה?"], "answer-hebrew");
}

/// A conversation of hundreds of answers has as many things in each other.
#[test]
fn hundreds_of_answers() {
    // (as much stack as the window's own thread has: see build.rs)
    let there = std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let n = 400;
        let mut html = "<div dir=ltr>The very first letter</div>".to_string();
        for k in 1..n {
            html = format!("<div dir=ltr>Answer {k}.</div><br><div class='gmail_quote gmail_quote_container'><div dir=ltr class=gmail_attr>On Mon, Dana wrote:<br></div><blockquote class=gmail_quote style='margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex'>{html}</blockquote></div>");
        }
        let mut d = desk(
            "answers",
            |s| {
                mails(s, 3);
                s.page("Ron <ron@x.com>", "On and on", &html, &["INBOX"], 0);
            },
            |_| {},
        );
        let began = std::time::Instant::now();
        d.open("On and on");
        assert!(d.w.sees(&format!("Answer {}.", n - 1)) && !d.w.sees("Dana wrote:"));
        let at = dots(&d).center();
        d.w.click(at);
        d.w.run(0.5);
        d.w.shot("answers");
        assert!(d.w.sees(&format!("Answer {}.", n - 2)));
        let laid = &d.app().bodies.values().find(|b| b.laid.is_some()).unwrap().laid.as_ref().unwrap().1;
        let all: Vec<&str> = laid.lines().map(|l| l.text.trim()).collect();
        println!("{} lines, {:.1?}", all.len(), began.elapsed());
        // (far in there's no room for two words beside each other)
        let all = format!(" {} ", all.join(" "));
        let missing: Vec<i32> = (1..n).filter(|k| !all.contains(&format!(" Answer {k}. "))).collect();
        assert!(missing.is_empty(), "{missing:?}");
        // answered: everything is still in it
        d.w.press('r');
        d.w.run(0.5);
        d.w.write("Enough!");
        d.w.key("ctrl+Enter");
        d.gone();
        let sent = &d.sent()[0];
        let (html, text) = (sent.html.clone().unwrap(), sent.text.clone().unwrap());
        assert!((1..n).all(|k| html.contains(&format!("Answer {k}.")) && text.contains(&format!("Answer {k}."))));
        assert!(html.contains("The very first letter") && text.contains("The very first letter"));
        println!("{} KB of HTML, {:.1?}", html.len() / 1024, began.elapsed());
    });
    assert!(there.unwrap().join().is_ok());
}

/// "Unsubscribe": with a request, with a mail, and on their page.
#[test]
fn unsubscribing() {
    let mut d = desk("unsub", |_| {}, |_| {});
    let url = d.g.url.clone();
    {
        let mut g = d.g.now();
        let (me, at) = (g.me.clone(), g.clock());
        let raw = |n: i64, how: &str| format!("From: List {n} <l{n}@x.com>\r\nTo: {me}\r\nSubject: Issue {n}\r\nMessage-ID: <l{n}@x.com>\r\n{how}Content-Type: text/plain; charset=utf-8\r\n\r\nHello {n}");
        g.put(&raw(1, &format!("List-Unsubscribe: <{url}/unsub?u=1>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n")), None, &["INBOX"], at - 60_000);
        g.put(&raw(2, "List-Unsubscribe: <mailto:off@x.com?subject=Off%20please>\r\n"), None, &["INBOX"], at - 120_000);
        g.put(&raw(3, "List-Unsubscribe: <https://x.com/off?u=3>\r\n"), None, &["INBOX"], at - 180_000);
        g.put(&raw(4, &format!("List-Unsubscribe: <{url}/unsub?u=4>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n")), None, &["INBOX"], at - 240_000);
    }
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    let ask = |d: &mut Desk, n: i64| {
        d.open(&format!("Issue {n} "));
        d.w.tap("Unsubscribe");
        d.w.run(0.5);
        assert!(d.w.sees(&format!("Unsubscribe from List {n}?")), "{:?}", d.w.texts());
    };
    ask(&mut d, 1);
    d.w.shot("unsubscribe");
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert_eq!(d.g.asked("/unsub"), 0);
    d.w.tap("Unsubscribe");
    d.w.run(0.5);
    d.w.key("Enter");
    d.w.run(0.6);
    d.calm();
    d.w.shot("unsubscribe-1");
    assert_eq!(d.g.asked("POST /unsub?u=1"), 1);
    assert_eq!(d.w.toast(), "Unsubscribed from List 1. It can take a few days for their mail to stop.");
    assert_eq!(d.w.launched("/unsub?u=1"), "");
    d.w.press('u');
    d.w.run(1.2);
    ask(&mut d, 2);
    d.w.key("Enter");
    d.w.run(0.6);
    d.gone();
    {
        let g = d.g.now();
        let m = g.sent()[0].read();
        assert_eq!((m.to[0].email.as_str(), m.subject.as_str()), ("off@x.com", "Off please"));
    }
    d.w.press('u');
    d.w.run(1.2);
    ask(&mut d, 3);
    d.w.tap("Go to website");
    d.w.run(0.6);
    assert_eq!(d.w.launched("off?u="), "https://x.com/off?u=3");
    d.w.press('u');
    d.w.run(1.2);
    // refused: their page is there still
    ask(&mut d, 4);
    d.g.trouble("/unsub", &[Trouble::Status(500, "no")]);
    d.w.key("Enter");
    d.w.run(0.6);
    d.calm();
    assert_eq!(d.w.said(), "List 4 didn't take the request. Their page is open in your browser to finish there.");
    assert_eq!(d.w.launched("/unsub?u=4"), format!("{url}/unsub?u=4"));
}

/// Where a picture isn't shown there are its words, and they lead where it would have; and what
/// only counts readers is never asked for.
#[test]
fn words_instead_of_pictures() {
    let mut d = desk("alts", |_| {}, |s| s.images = true);
    let url = d.g.url.clone();
    {
        let mut g = d.g.now();
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbImage::from_pixel(80, 80, image::Rgb([20, 200, 20])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        g.pictures.insert("/there.png".into(), png.into_inner());
        let html = format!("<p>Hello you</p><p><a href=\"https://x.com/shop\"><img src=\"{url}/gone.png\" alt=\"Our shop\" width=300 height=60></a></p><p><img src=\"{url}/there.png\" alt=\"A green one\" width=80 height=80></p><img src=\"{url}/open.gif?u=1\" width=1 height=1 alt=\"Counted\"><p>Bye now</p>");
        g.page("Shop <shop@x.com>", "Pictures", &html, &["INBOX"], 1);
    }
    d.g.trouble("GET /gone.png", &[Trouble::Status(404, "Not found")]);
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    d.open("Pictures");
    d.w.until_seen(10.0, "Our shop");
    d.calm();
    d.w.shot("alt-texts");
    let green = d.w.at("Bye now") - vec2(0.0, 100.0);
    assert_eq!(d.w.color(green), [20, 200, 20]);
    assert!(!d.w.sees("A green one") && !d.w.sees("Counted"), "{:?}", d.w.texts());
    assert_eq!((d.g.asked("GET /there.png"), d.g.asked("GET /gone.png"), d.g.asked("GET /open.gif")), (1, 1, 0));
    d.w.tap("Our shop");
    assert_eq!(d.w.launched("https://x.com/shop"), "https://x.com/shop");
    // the same with pictures that aren't wanted
    d.w.app.s.images = false;
    d.w.run(0.5);
    d.w.shot("alt-texts-off");
    assert!(d.w.sees("Our shop") && d.w.sees("A green one") && !d.w.sees("Counted"), "{:?}", d.w.texts());
    assert_eq!(d.g.asked("GET /open.gif"), 0);
}

/// A mail that can't be read at first.
#[test]
fn a_mail_that_does_not_load() {
    let mut d = desk("noload", |s| mails(s, 3), |_| {});
    d.g.now().offline = true;
    d.w.tap("Subject 1 ");
    assert!(d.w.until(40.0, |a| a.thread_error.is_some()), "it says nothing");
    d.w.run(0.3);
    d.w.shot("noload");
    let said = d.w.texts();
    d.g.now().offline = false;
    d.w.tap("Try again");
    assert!(d.w.until(20.0, |a| a.shown_now().is_some()), "{said:?}");
    d.w.run(0.5);
    assert!(d.w.sees("Text of mail 1."));
    d.calm();
}

/// The buttons on an attachment, and all of them at once.
/// What there's no room for beside the rest goes on under it, from where the text starts: a
/// conversation's labels, a message's files, the reactions to it, the buttons to answer it.
#[test]
fn rows_start_where_the_text_does() {
    let mut d = desk(
        "wrapped",
        |s| {
            let mut on = vec!["INBOX".to_string()];
            for k in 1..=7 {
                s.labels.push(serde_json::json!({ "id": format!("Label_{k}"), "name": format!("Label {k} with a long name"), "type": "user", "labelListVisibility": "labelHide" }));
                on.push(format!("Label_{k}"));
            }
            let on: Vec<&str> = on.iter().map(|l| l.as_str()).collect();
            let names: Vec<String> = (1..=7).map(|k| format!("file{k}.zip")).collect();
            let files: Vec<(&str, &str, &[u8])> = names.iter().map(|n| ("application/zip", n.as_str(), b"zip".as_slice())).collect();
            let m = s.mail_with("Ron <ron@x.com>", "Papers", &files, &on, 50);
            let to = m.read().message_id;
            for (k, e) in ["👍", "❤️", "😂", "🎉", "😮", "🙏", "👏", "🔥", "😢", "👀"].iter().enumerate() {
                crate::apptest_react::reaction(s, &format!("P{k} <p{k}@x.com>"), &to, &m.thread, e);
            }
        },
        |s| s.inbox_chip = true,
    );
    for w in [1400.0, 900.0, 760.0, 700.0] {
        d.w.resize(w, 860.0);
        // (its many labels are where the subject would be)
        d.w.click(pos2(390.0, 138.0));
        d.w.run(0.6);
        d.calm();
        let left = d.w.find("Please see Papers.").unwrap().left();
        // (the left edges of things with a name like this, by rows)
        let rows = |d: &Desk, what: &dyn Fn(&str) -> bool, pad: f32| {
            let mut v: Vec<(i32, f32)> = d.w.seen().into_iter().filter(|t| what(t.0.trim()) && t.1.left() > 256.0).map(|t| (t.1.center().y.round() as i32, t.1.left() - pad)).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            v.dedup_by(|a, b| (a.0 - b.0).abs() < 8);
            v
        };
        let labels = rows(&d, &|t| t.starts_with("Label "), 5.0);
        // (the first of them is beside the subject)
        assert!(labels.len() > 1 && labels[1..].iter().all(|r| (r.1 - left).abs() < 1.5), "{w}: {left}, {labels:?}");
        let files = rows(&d, &|t| t.starts_with("file"), 10.0);
        assert!(files.len() > 1 && files.iter().all(|r| (r.1 - left).abs() < 1.5), "{w}: {left}, {files:?}");
        d.w.shot(&format!("wrapped-{w}"));
        d.w.hover(pos2(w - 200.0, 500.0));
        d.w.wheel(-3000.0);
        let likes = rows(&d, &|t| t.ends_with("  1"), 11.0);
        assert!(!likes.is_empty() && (w > 800.0 || likes.len() > 1) && likes.iter().all(|r| (r.1 - left).abs() < 1.5), "{w}: {left}, {likes:?}");
        d.w.shot(&format!("wrapped-{w}-end"));
        d.w.key("Escape");
        d.w.run(0.4);
    }
}

#[test]
fn attachments() {
    let mut d = desk(
        "tiles",
        |s| {
            s.mail_with("Ron <ron@x.com>", "Papers", &[("application/zip", "a.zip", b"zip one"), ("text/plain", "notes.txt", b"some notes"), ("application/x-msdownload", "tool.exe", b"MZ")], &["INBOX"], 5);
        },
        |s| s.ask_download = false,
    );
    d.open("Papers ");
    // (names stand in marks of their own, for the direction they're written in)
    let said = |d: &Desk| d.w.toast().replace(['\u{2068}', '\u{2069}'], "");
    let folder = crate::sys::downloads_dir();
    let p = d.w.at("a.zip");
    d.w.hover(p + vec2(0.0, -40.0));
    d.w.run(0.3);
    d.w.shot("tile-hover");
    let b = d.icon_below(icon::DOWNLOAD, p.y - 60.0);
    d.w.click(b);
    d.w.run(0.5);
    d.calm();
    assert_eq!(said(&d), "Saved a.zip to Downloads");
    assert_eq!(std::fs::read(folder.join("a.zip")).unwrap(), b"zip one");
    let p = d.w.at("notes.txt");
    d.w.hover(p + vec2(0.0, -40.0));
    d.w.run(0.3);
    let b = d.icon_below(icon::OPEN, p.y - 60.0);
    d.w.click(b);
    d.w.run(0.5);
    d.calm();
    let open = d.w.launched("notes.txt");
    assert!(open.contains("gmail-rs-test-open-") && std::fs::read(&open).unwrap() == b"some notes", "{open}");
    // a program is only saved
    let p = d.w.at("tool.exe");
    d.w.hover(p + vec2(0.0, -40.0));
    d.w.run(0.3);
    d.w.click(p + vec2(0.0, -40.0));
    d.w.run(0.5);
    d.calm();
    assert_eq!(d.w.launched("tool.exe"), "");
    d.w.hover(pos2(700.0, 800.0));
    let all = d.w.seen().into_iter().find(|t| t.0 == icon::DOWNLOAD && t.1.left() > 1200.0).expect("all of them").1.center();
    d.w.click(all);
    d.w.run(0.5);
    d.calm();
    assert_eq!(said(&d), "Saved 3 files to Downloads");
    for (name, what) in [("a (1).zip", "zip one".as_bytes()), ("notes.txt", b"some notes")] {
        assert_eq!(std::fs::read(folder.join(name)).unwrap(), what, "{name}");
    }
}
