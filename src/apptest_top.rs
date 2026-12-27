//! The bar at the top, what's said at the bottom left, links and small menus (see apptest.rs).

use crate::app::{Act, Page};
use crate::apptest::{Desk, SPEED, desk, mails};
use crate::config::{AccountInfo, ClientCreds, Settings};
use crate::drive::Win;
use crate::fake::{Fake, Trouble};
use crate::keep::tests::scratch;
use crate::mail::{Account, Folder};
use crate::model::*;
use crate::theme::icon;
use egui::{pos2, vec2};

impl Desk {
    /// What's said at the bottom left, without the marks around names.
    fn told(&self) -> String {
        self.w.toast().replace(['\u{2068}', '\u{2069}'], "")
    }

    /// A click on the app's name.
    pub(crate) fn name(&mut self) {
        self.w.click(pos2(120.0, 32.0));
        self.w.run(0.3);
        self.calm();
    }

    /// The × of it.
    fn cross(&self) -> egui::Pos2 {
        self.w.seen().into_iter().filter(|t| t.0 == icon::CLOSE && t.1.top() > 780.0).next_back().expect("a ×").1.center()
    }
}

#[test]
fn said_at_the_bottom_left() {
    let mut d = desk("said", |s| drop(s.mail_with("Ron <ron@x.com>", "Papers", &[("text/plain", "said.txt", b"some notes")], &["INBOX"], 5)), |s| s.ask_download = false);
    d.open("Papers");
    let save = |d: &mut Desk| {
        let p = d.w.at("said.txt");
        d.w.hover(p + vec2(0.0, -40.0));
        d.w.run(0.3);
        let b = d.icon_below(icon::DOWNLOAD, p.y - 60.0);
        d.w.click(b);
        d.w.run(0.6);
        d.w.settle();
        assert!(d.told().starts_with("Saved said"), "{}", d.told());
    };
    save(&mut d);
    d.w.shot("toast-saved");
    d.w.tap("Show in folder");
    d.w.run(0.6);
    d.w.settle();
    assert!(d.w.launched("folder of ").ends_with("said.txt") && d.app().toasts.is_empty(), "{:?}", d.w.launched("folder of "));
    save(&mut d);
    d.w.tap("Open");
    d.w.run(0.6);
    assert!(d.w.launched("said (1).txt").contains("Downloads") && d.app().toasts.is_empty());
    // closed by its ×
    save(&mut d);
    let x = d.cross();
    d.w.click(x);
    d.w.run(0.2);
    assert!(d.app().toasts.is_empty());
    // it goes by itself, but not from under the mouse
    save(&mut d);
    d.w.hover(pos2(60.0, 835.0));
    d.w.run(9.0);
    assert!(!d.app().toasts.is_empty());
    d.w.hover(pos2(700.0, 500.0));
    d.w.run(3.0);
    assert!(d.app().toasts.is_empty());
}

/// More accounts than there's room for: a part of them is behind "+N".
#[test]
fn many_accounts() {
    let g = Fake::start();
    let accts: Vec<Account> = (0..14).map(|k| Account { info: AccountInfo { email: format!("person{k}.many@gmail.com"), name: format!("Person {k}"), ..Default::default() }, ..Default::default() }).collect();
    let s = Settings { accounts: accts.iter().map(|a| a.info.clone()).collect(), active: accts[0].info.email.clone(), notifications: false, images: false, ..Default::default() };
    let store = scratch("many");
    let mut d = Desk { w: Win::new(SPEED, |ctx| crate::app::App::with(ctx, s, None, accts, store)), g, me: "person0.many@gmail.com".into() };
    d.w.run(0.6);
    // a wide window has them all
    let faces = |d: &Desk| d.w.seen().iter().filter(|t| t.0 == "P" && t.1.top() < 60.0).count();
    d.w.shot("many-wide");
    assert_eq!(faces(&d), 14, "{:?}", d.w.texts());
    assert!(!d.w.texts().iter().any(|t| t.starts_with('+') && t.len() > 1));
    d.w.resize(820.0, 700.0);
    d.w.run(0.6);
    d.w.shot("many-narrow");
    let more = d.w.seen().into_iter().find(|t| t.0.starts_with('+') && t.0.len() > 1 && t.1.top() < 60.0).unwrap_or_else(|| panic!("{:?}", d.w.texts()));
    assert_eq!(faces(&d) + more.0[1..].parse::<usize>().unwrap(), 14, "{}", more.0);
    d.w.click(more.1.center());
    d.w.run(0.5);
    d.w.shot("many-menu");
    assert!(d.app().account_menu && d.w.sees("Your other accounts (13)"));
    // the last one of them, after scrolling
    let at = d.w.at("Person 1");
    d.w.hover(at);
    for _ in 0..20 {
        d.w.wheel(-200.0);
        d.w.run(0.1);
    }
    d.w.run(0.6);
    d.w.shot("many-menu-end");
    d.w.tap("person13.many@gmail.com");
    d.w.run(0.5);
    assert_eq!((d.app().cur, d.app().account_menu), (13, false));
    // by keyboard, and with none there
    d.w.key("ctrl+3");
    d.w.run(0.3);
    assert_eq!(d.app().cur, 2);
}

/// Google says that the app may not use Gmail yet: how to change that.
#[test]
fn the_api_is_off() {
    let mut d = desk("apioff", |s| mails(s, 2), |_| {});
    d.w.app.client = Some(ClientCreds { id: "4711-app.apps.googleusercontent.com".into(), ..Default::default() });
    let off = "Gmail API has not been used in project 4711 before or it is disabled. Enable it by visiting https://console.developers.google.com/apis/api/gmail.googleapis.com/overview?project=4711 then retry.";
    d.g.trouble("history", &[Trouble::Status(403, off)]);
    d.w.app.poll(0);
    assert!(d.w.until(20.0, |a| a.accts[0].error.is_some()));
    d.w.run(0.3);
    d.w.shot("api-off");
    assert!(d.w.sees("Enable the Gmail API"), "{:?} {:?}", d.app().accts[0].error, d.w.texts());
    d.w.tap("Enable the Gmail API");
    d.w.run(0.2);
    assert!(d.w.launched("gmail.googleapis.com").contains("project=4711"), "{}", d.w.launched("gmail.googleapis.com"));
    d.w.tap("Try again");
    d.w.run(0.5);
    d.calm();
    assert!(d.app().accts[0].error.is_none() && !d.w.sees("Enable the Gmail API") && d.rows().len() == 2);
}

/// Where a link goes is said at the bottom left, and a click opens it there.
#[test]
fn links_in_a_mail() {
    let mut d = desk("links", |s| {
        let (me, at) = (s.me.clone(), s.clock());
        let html = "<p>Look at <a href=\"https://links.example.com/page?a=1&amp;b=2\">our page</a> or write to <a href=\"mailto:help@x.com?subject=Hello%20there&cc=boss@x.com&body=Dear%20all\">the desk</a>.</p><p>Plain: www.example.org/plain</p>";
        s.put(&format!("From: Shop <shop@x.com>\r\nTo: {me}\r\nSubject: Two links\r\nMessage-ID: <k1@x.com>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}"), None, &["INBOX"], at - 60_000);
    }, |_| {});
    d.open("Two links");
    d.w.run(0.3);
    let at = d.w.word("our page");
    d.w.hover(at);
    d.w.run(0.3);
    d.w.shot("link-under-mouse");
    let line = d.w.seen().into_iter().find(|t| t.0.contains("links.example.com")).expect("where it goes").1;
    assert!(line.left() < 20.0 && line.bottom() > 860.0, "{line:?}");
    d.w.click(at);
    d.w.run(0.2);
    assert_eq!(d.w.launched("links.example.com"), "https://links.example.com/page?a=1&b=2");
    // an address opens a message to it, with what the link says
    let at = d.w.word("the desk");
    d.w.click(at);
    d.w.run(0.5);
    let c = &d.app().composes[0];
    assert_eq!((c.to.list[0].email.as_str(), c.cc.list[0].email.as_str(), c.subject.as_str(), c.body.trim_end()), ("help@x.com", "boss@x.com", "Hello there", "Dear all"));
    d.w.app.composes.clear();
    d.w.run(0.6);
    // (one that's only written out)
    let at = d.w.word("www.example.org/plain");
    d.w.click(at);
    d.w.run(0.3);
    assert_eq!(d.w.launched("example.org"), "http://www.example.org/plain");
}

/// The logo, the gear, and the ways from a menu into the settings and back.
#[test]
fn ways_through_the_top() {
    let mut d = desk("ways", |s| mails(s, 3), |_| {});
    d.go(Folder::Inbox);
    d.go(Folder::Label(SENT.into()));
    d.name();
    assert_eq!(d.app().folder, Folder::Inbox);
    d.open("Subject 1");
    d.w.press('l');
    d.w.run(0.4);
    d.w.tap("Manage labels");
    d.w.run(0.4);
    assert!(d.app().page == Page::Settings && d.w.sees("Show in label list"), "{:?}", d.w.texts());
    let gear = d.w.at(icon::SETTINGS);
    d.w.click(gear);
    d.w.run(0.4);
    assert!(d.app().page == Page::Mail);
    // snoozed from its menu, and back from the same one
    d.go(Folder::Inbox);
    let me = d.me.clone();
    let id = d.row("Subject 2").unwrap().id;
    d.check(&["Subject 2"]);
    d.w.press('b');
    d.w.run(0.4);
    d.w.shot("snooze-menu");
    assert!(d.w.sees("Snooze until…") && !d.w.sees("Unsnooze"));
    d.w.tap("Tomorrow");
    d.w.run(0.4);
    d.calm();
    assert!(d.app().local.snooze_of(&me, &id).is_some() && !d.rows().contains(&"Subject 2".to_string()));
    d.go(Folder::Label(SNOOZED.into()));
    d.check(&["Subject 2"]);
    d.w.press('b');
    d.w.run(0.4);
    d.w.tap("Unsnooze");
    d.w.run(0.4);
    d.calm();
    assert!(d.app().local.snooze_of(&me, &id).is_none());
    assert_eq!(d.labels("Subject 2"), "INBOX");
    d.w.app.acts.push(Act::Go(Folder::Inbox));
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.rows().len(), 3);
}
