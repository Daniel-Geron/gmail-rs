//! Several accounts against the stand-in (see apptest.rs), one mailbox each: the combined inbox,
//! switching, writing from another address, and an account that's signed out.

use crate::app::{Act, App, Page, Popup};
use crate::apptest::{Desk, SPEED, account, mails, starting, two_accounts};
use crate::backend::App as _;
use crate::config::Settings;
use crate::drive::Win;
use crate::fake::{Fake, State};
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::pos2;

/// Where the second account's picture is at the top right.
const OTHER: egui::Pos2 = pos2(1127.0, 32.0);

fn labels(g: &Fake, subject: &str) -> String {
    let g = g.now();
    let t = g.mail.iter().find(|m| m.read().subject == subject).unwrap_or_else(|| panic!("no mail {subject:?}")).thread.clone();
    g.labels_of(&t)
}

/// Work mail, between the minutes of the other account's.
fn work(s: &mut State) {
    for k in 0..4i64 {
        // (half a minute off, so that the order is plain)
        let m = s.mail_from(&format!("Colleague {k} <c{k}@work.com>"), &format!("Work {k}"), &format!("Work text {k}."), None, &["INBOX", "UNREAD"], k + 1);
        s.mail.iter_mut().find(|x| x.id == m.id).unwrap().date -= 30_000;
    }
    s.labels.push(serde_json::json!({ "id": "Label_9", "name": "Clients", "type": "user" }));
}

#[test]
fn all_inboxes() {
    let (mut d, g2) = two_accounts("both", |s| mails(s, 4), work, |_| {});
    d.w.tap("All inboxes");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Subject 0", "Work 0", "Subject 1", "Work 1", "Subject 2", "Work 2", "Subject 3", "Work 3"]);
    d.w.shot("both");
    // read, archived and brought back, each in its own mailbox
    d.open("Work 1");
    d.w.until_seen(5.0, "Work text 1.");
    assert_eq!(labels(&g2, "Work 1"), "INBOX");
    d.w.shot("both-open");
    // (an answer goes out from the account it came to)
    d.w.press('r');
    d.w.run(0.6);
    assert_eq!(d.app().composes[0].from.email, "work.both@gmail.com");
    d.w.write("From work");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!((g2.now().sent().len(), d.sent().len()), (1, 0));
    d.w.press('u');
    d.w.run(0.4);
    d.calm();
    let row = d.rows().iter().position(|r| r == "Work 1").unwrap();
    d.w.app.cursor = Some(row);
    d.w.press('e');
    d.w.run(0.3);
    d.calm();
    assert!(!labels(&g2, "Work 1").contains("INBOX") && !d.rows().contains(&"Work 1".to_string()));
    d.w.press('z');
    d.w.run(0.3);
    d.calm();
    assert!(labels(&g2, "Work 1").contains("INBOX") && d.rows().contains(&"Work 1".to_string()));
    // several at once, from both
    for s in ["Subject 1", "Work 2", "Subject 3"] {
        let y = d.w.at(s).y;
        d.w.click(pos2(280.0, y));
    }
    assert_eq!(d.app().selected.len(), 3);
    d.w.frame(vec![egui::Event::Text("#".into())]);
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "3 conversations moved to Trash.");
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), labels(&g2, "Work 2").as_str(), d.labels("Subject 3").as_str()), ("TRASH", "TRASH,UNREAD", "TRASH,UNREAD"));
    d.w.tap("Undo");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), labels(&g2, "Work 2").as_str(), d.labels("Subject 3").as_str()), ("INBOX", "INBOX,UNREAD", "INBOX,UNREAD"));
    assert_eq!(d.rows().len(), 8);
    // everything read
    d.w.click(pos2(382.0, 90.0));
    d.w.run(0.3);
    d.w.tap("Mark all as read");
    d.w.run(0.3);
    d.calm();
    assert!([&d.g, &g2].iter().all(|g| g.now().mail.iter().all(|m| !m.has("UNREAD"))));
    // new mail in either comes in by itself
    g2.now().mail_from("Boss <boss@work.com>", "Urgent", "now", None, &["INBOX", "UNREAD"], 0);
    d.w.until_seen(10.0, "Urgent");
    d.calm();
    assert_eq!(d.rows()[0], "Urgent");
    // searched in both
    d.w.press('/');
    d.w.write("subject:\"Subject 2\"\n");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Subject 2"]);
    d.w.press('/');
    d.w.key("ctrl+A");
    d.w.write("from:c3@work.com\n");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Work 3"]);
    d.w.shot("both-search");
    // and out of the search
    d.w.click(pos2(908.0, 32.0));
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows().len(), 9);
}

/// A click on the app's name goes to the inbox one was in last, from wherever one is.
#[test]
fn the_name_goes_to_the_last_inbox() {
    let (mut d, g2) = two_accounts("name", |s| mails(s, 4), work, |_| {});
    let (both, sent) = (Folder::Unified(String::new()), Folder::Label(SENT.into()));
    let (me, other) = (d.me.clone(), d.app().accts[1].info.email.clone());
    let at = |d: &Desk| (d.app().folder.clone(), d.app().me(), d.app().open.is_none() && d.app().page == Page::Mail);
    let all = |d: &Desk| at(d) == (both.clone(), me.clone(), true) && d.rows().len() == 8;
    // at first that's All Mail
    d.go(sent.clone());
    d.name();
    assert_eq!(at(&d), (Folder::All, me.clone(), true));
    // from a conversation of the other account
    d.w.tap("All inboxes");
    d.w.run(0.3);
    d.calm();
    d.open("Work 1");
    assert_eq!(d.app().me(), other);
    d.w.shot("name-before");
    d.name();
    d.w.shot("name-after");
    assert!(all(&d), "{:?} {:?}", at(&d), d.rows());
    // from another folder, the settings, a search in both and one in one of them
    d.go(sent.clone());
    d.name();
    assert!(all(&d));
    d.w.app.acts.push(Act::Settings);
    d.w.run(0.5);
    d.name();
    assert!(all(&d));
    d.w.press('/');
    d.w.write("from:c3@work.com\n");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Work 3"]);
    d.name();
    assert!(all(&d) && d.app().search.is_empty());
    d.go(sent.clone());
    d.w.press('/');
    d.w.write("Subject\n");
    d.w.run(0.3);
    d.calm();
    assert!(matches!(&d.app().folder, Folder::Search(_)), "{:?}", d.app().folder);
    // (out of that with the ×: All Mail is there then, but nobody went to it)
    let x = d.w.seen().into_iter().find(|t| t.0 == icon::CLOSE && t.1.top() < 60.0).expect("a ×").1.center();
    d.w.click(x);
    d.w.run(0.3);
    d.calm();
    assert_eq!(at(&d), (Folder::All, me.clone(), true));
    d.name();
    assert!(all(&d));
    // a notification, and "View message", show a conversation in its own account (and after that
    // one's back in the first one)
    let thread = g2.now().mail.iter().find(|m| m.read().subject == "Work 2").unwrap().thread.clone();
    d.w.app.asked_for(&other, &thread);
    d.w.until_seen(10.0, "Work text 2.");
    d.calm();
    d.w.key("Escape");
    d.w.run(0.3);
    d.calm();
    assert_eq!(at(&d), (Folder::All, other.clone(), true));
    d.name();
    assert!(all(&d) && d.app().s.active == me);
    let id = d.w.app.toast("Message sent.", None);
    d.w.app.toasts.iter_mut().find(|t| t.id == id).unwrap().view = Some((other.clone(), thread.clone()));
    d.w.run(0.3);
    d.w.tap("View message");
    d.w.until_seen(10.0, "Work text 2.");
    d.calm();
    assert_eq!((d.app().folder.clone(), d.app().me()), (Folder::All, other.clone()));
    d.name();
    assert!(all(&d));
    // the other account's own inboxes, once one goes there
    d.w.key("ctrl+2");
    d.w.run(0.3);
    d.calm();
    d.go(sent.clone());
    d.name();
    assert_eq!(at(&d), (Folder::All, other.clone(), true));
    d.go(Folder::Inbox);
    d.go(sent.clone());
    d.name();
    assert_eq!((at(&d), d.rows().len()), ((Folder::Inbox, other.clone(), true), 4));
    // (also from what a notification of the first one shows)
    let first = d.g.now().mail.iter().find(|m| m.read().subject == "Subject 2").unwrap().thread.clone();
    d.w.app.asked_for(&me, &first);
    d.w.until_seen(10.0, "Text of mail 2.");
    d.calm();
    assert_eq!(d.app().me(), me);
    d.name();
    assert_eq!((at(&d), d.rows().len()), ((Folder::Inbox, other.clone(), true), 4));
    // back to both with the mouse's button or Alt+left
    d.w.tap("All inboxes");
    d.w.run(0.3);
    d.calm();
    d.w.key("ctrl+1");
    d.w.run(0.3);
    d.calm();
    d.w.key("alt+ArrowLeft");
    d.w.run(0.3);
    d.calm();
    d.go(sent.clone());
    d.name();
    assert_eq!((at(&d).0, d.rows().len()), (both.clone(), 8));
    // with one account left there's nothing to combine
    d.w.app.acts.push(Act::SignOutNow(1));
    d.w.run(0.4);
    d.calm();
    d.go(sent);
    d.name();
    assert_eq!((at(&d), d.rows().len()), ((Folder::All, me, true), 4));
}

/// The app starts with the inbox one was in last.
#[test]
fn starts_with_the_last_inbox() {
    let both = Folder::Unified(String::new());
    let kept = Settings { last_inbox: both.clone(), ..Default::default() };
    let text = serde_json::to_string(&kept).unwrap();
    assert!(text.contains(r#""last_inbox":{"Unified":""}"#), "{text}");
    let kept: Settings = serde_json::from_str(&text).unwrap();
    let begin = |name: &str, set: &dyn Fn(&mut Settings)| two_accounts(name, |s| mails(s, 3), work, set).0;
    let mut d = begin("start-both", &|s| s.last_inbox = kept.last_inbox.clone());
    assert_eq!((&d.app().folder, d.app().me() == d.me, d.rows().len()), (&both, true, 7));
    d.w.shot("starts-with-both");
    // (nothing was asked for that isn't on screen)
    assert!(!d.g.now().log.iter().any(|l| l.contains("threads?") && !l.contains("INBOX")), "{:#?}", d.g.now().log);
    // new mail comes in by itself from there on
    d.g.now().mail_from("Boss <boss@x.com>", "Urgent", "now", None, &["INBOX", "UNREAD"], 0);
    d.w.until_seen(10.0, "Urgent");
    // an account's inbox: of the account it was
    let d = begin("start-inbox", &|s| (s.last_inbox, s.active) = (Folder::Inbox, s.accounts[1].email.clone()));
    assert_eq!((&d.app().folder, d.app().me().as_str(), d.rows().len()), (&Folder::Inbox, "work.start-inbox@gmail.com", 4));
    // always All Mail, if that's wanted
    let d = begin("start-mail", &|s| (s.last_inbox, s.start_in_last) = (both.clone(), false));
    assert_eq!((&d.app().folder, d.rows().len()), (&Folder::All, 3));
}

/// ... and a notification that starts it still shows its conversation.
#[test]
fn starts_for_a_notification() {
    let both = Folder::Unified(String::new());
    let (mut d, g2) = two_accounts("startclick", |s| mails(s, 3), work, |s| s.last_inbox = both.clone());
    let (me, other) = (d.me.clone(), d.app().accts[1].info.email.clone());
    let of = |g: &Fake, subject: &str| g.now().mail.iter().find(|m| m.read().subject == subject).unwrap().thread.clone();
    for (acct, thread, text, behind) in [(&me, of(&d.g, "Subject 1"), "Text of mail 1.", &both), (&other, of(&g2, "Work 2"), "Work text 2.", &Folder::All)] {
        d.w.app.on_exit();
        let (s, store) = (d.w.app.s.clone(), d.w.app.store.clone());
        let accts = vec![account(&d.g, &me), account(&g2, &other)];
        d.w = Win::new(SPEED, |ctx| {
            let mut app = App::with(ctx, s, None, accts, store);
            app.asked_for(acct, &thread);
            app
        });
        d.w.until_seen(10.0, text);
        d.calm();
        assert_eq!((&d.app().folder, &d.app().me(), d.app().open.as_ref()), (behind, acct, Some(&thread)));
        d.name();
        assert_eq!((&d.app().folder, &d.app().me(), d.rows().len()), (&both, &me, 7));
    }
}

/// What the combined inbox had last time is there at once, and then what has come since.
#[test]
fn both_at_once_the_next_time() {
    let both = Folder::Unified(String::new());
    let (mut d, g2) = two_accounts("again", |s| mails(s, 30), work, |s| (s.last_inbox, s.page_size) = (both.clone(), 10));
    let was = d.rows();
    assert_eq!((was.len(), was[0].as_str(), was[1].as_str(), d.app().merged.next.is_some()), (10, "Subject 0", "Work 0", true));
    let (me, other) = (d.me.clone(), d.app().accts[1].info.email.clone());
    let again = |d: &mut Desk| {
        d.w.app.on_exit();
        let (s, store) = (d.w.app.s.clone(), d.w.app.store.clone());
        let mut accts = vec![account(&d.g, &me), account(&g2, &other)];
        accts.iter_mut().for_each(|a| crate::mail::load_cache(a, s.rows()));
        d.g.now().log.clear();
        // (a single frame: no answer is here yet)
        d.w = Win::new(SPEED, |ctx| App::with(ctx, s, None, accts, store));
    };
    again(&mut d);
    assert_eq!((d.rows(), d.app().merged.loading, d.app().merged.next.is_some()), (was.clone(), true, true));
    assert!(d.w.sees("Subject 0") && d.w.sees("Work 0"), "{:?}", d.w.texts());
    d.calm();
    assert_eq!(d.rows(), was);
    // nothing has changed: no row was asked for again
    let asked: Vec<String> = d.g.now().log.iter().filter(|l| l.contains("format=metadata")).cloned().collect();
    assert!(asked.is_empty(), "{asked:#?}");
    // more than a page of mail comes while it's closed, and one is gone: no gap, nothing twice
    d.w.app.on_exit();
    for k in 0..14i64 {
        let m = d.g.now().mail_from("New <new@x.com>", &format!("New {k}"), "new", None, &["INBOX", "UNREAD"], 0);
        d.g.now().mail.iter_mut().find(|x| x.id == m.id).unwrap().date -= k * 1000;
    }
    let gone = g2.now().mail.iter().find(|m| m.read().subject == "Work 0").unwrap().id.clone();
    g2.now().relabel(&gone, &["TRASH"], &["INBOX"]);
    again(&mut d);
    assert_eq!(d.rows(), was);
    d.calm();
    let news = |r: std::ops::Range<usize>| r.map(|k| format!("New {k}")).collect::<Vec<_>>();
    assert_eq!(d.rows(), news(0..10));
    d.w.app.acts.push(Act::Page(1));
    d.w.run(0.3);
    d.calm();
    let mut second = news(10..14);
    second.extend(["Subject 0", "Subject 1", "Work 1", "Subject 2", "Work 2", "Subject 3"].map(String::from));
    assert_eq!(d.rows(), second);
    // All Mail, too, begins with what's known, though it wasn't looked at for long
    d.w.app.s.start_in_last = false;
    again(&mut d);
    assert_eq!((&d.app().folder, d.rows()), (&Folder::All, news(0..10)));
    d.calm();
    assert_eq!(d.rows(), news(0..10));
}

/// With a conversation of the other account open in the combined inbox, what's at the left is that
/// account's, and a click there stays in it. The combined inbox is the first one's all the time.
#[test]
fn at_the_left_of_an_open_mail() {
    let both = Folder::Unified(String::new());
    // (a label with the same id in each: they have nothing to do with each other)
    let first = |s: &mut State| {
        mails(s, 4);
        s.labels.push(serde_json::json!({ "id": "Label_9", "name": "Family", "type": "user" }));
        s.mail.iter_mut().filter(|m| m.id.ends_with('3')).for_each(|m| m.labels.push("Label_9".into()));
    };
    let second = |s: &mut State| {
        work(s);
        let some: Vec<String> = s.mail.iter().filter(|m| ["Work 1", "Work 2"].contains(&m.read().subject.as_str())).map(|m| m.id.clone()).collect();
        s.mail.iter_mut().filter(|m| some.contains(&m.id)).for_each(|m| m.labels.push("Label_9".into()));
        s.mail_from("Dana <x@x.com>", "Sent from work", "x", None, &["SENT"], 9);
    };
    let (mut d, _g2) = two_accounts("left", first, second, |s| s.last_inbox = both.clone());
    let (me, other) = (d.me.clone(), d.app().accts[1].info.email.clone());
    let label = Folder::Label("Label_9".into());
    // (at the left, or in the open mail's subject line)
    let tap = |d: &mut Desk, name: &str, left: bool| {
        let all = d.w.seen();
        let r = all.iter().find(|t| t.0 == name && (t.1.left() < 256.0) == left).unwrap_or_else(|| panic!("no {name:?}: {:?}", d.w.texts())).1;
        d.w.click(r.center());
        d.w.run(0.3);
        d.calm();
    };
    // whose labels are there
    let labels_of = |d: &Desk| {
        let at_left = |name: &str| d.w.seen().iter().any(|t| t.0 == name && t.1.left() < 256.0);
        match (at_left("Family"), at_left("Clients")) {
            (true, false) => me.clone(),
            (false, true) => other.clone(),
            _ => panic!("{:?}", d.w.texts()),
        }
    };
    let is = |d: &Desk, f: &Folder, who: &str| {
        assert_eq!(labels_of(d), who);
        assert_eq!((&d.app().folder, d.app().me().as_str(), d.app().open.is_none()), (f, who, true));
        // (nobody moved for good)
        assert_eq!((d.app().accts[d.app().home_cur].info.email.as_str(), &d.app().s.active, &d.app().s.last_inbox), (me.as_str(), &me, &both));
    };
    is(&d, &both, &me);
    // its label, at the left and at its subject
    for left in [true, false] {
        d.open("Work 1");
        assert_eq!((d.app().me(), labels_of(&d)), (other.clone(), other.clone()));
        tap(&mut d, "Clients", left);
        is(&d, &label, &other);
        assert_eq!(d.rows(), ["Work 1", "Work 2"]);
        d.w.shot("left-label");
        d.name();
        is(&d, &both, &me);
        assert_eq!(d.rows().len(), 8);
    }
    // any other folder, by mouse and by keyboard, and on from there
    d.open("Work 1");
    tap(&mut d, "Sent", true);
    is(&d, &Folder::Label(SENT.into()), &other);
    assert_eq!(d.rows(), ["Sent from work"]);
    tap(&mut d, "Starred", true);
    is(&d, &Folder::Label(STARRED.into()), &other);
    tap(&mut d, "All inboxes", true);
    is(&d, &both, &me);
    d.open("Work 1");
    d.w.press('g');
    d.w.press('t');
    d.w.run(0.3);
    d.calm();
    is(&d, &Folder::Label(SENT.into()), &other);
    // a new message from there is the other one's, one from the combined inbox the first one's
    d.w.press('c');
    d.w.run(0.6);
    assert_eq!(d.app().composes[0].from.email, other);
    d.w.key("Escape");
    d.w.run(0.6);
    d.name();
    d.w.press('c');
    d.w.run(0.6);
    assert_eq!(d.app().composes[0].from.email, me);
    d.w.key("Escape");
    d.w.run(0.6);
    // back and forward through all that
    d.open("Work 2");
    let open = d.app().open.clone();
    tap(&mut d, "Clients", true);
    d.w.key("alt+ArrowLeft");
    d.w.run(0.3);
    d.calm();
    assert_eq!((&d.app().folder, &d.app().open, d.app().me()), (&both, &open, other.clone()));
    d.w.key("alt+ArrowLeft");
    d.w.run(0.3);
    d.calm();
    is(&d, &both, &me);
    d.w.key("alt+ArrowRight");
    d.w.key("alt+ArrowRight");
    d.w.run(0.3);
    d.calm();
    is(&d, &label, &other);
    d.name();
    is(&d, &both, &me);
    // "Manage labels" are the other one's, too, until the settings are left
    d.open("Work 1");
    tap(&mut d, "More", true);
    tap(&mut d, "Manage labels", true);
    assert!(d.app().page == Page::Settings && d.app().me() == other && !d.w.sees("Family"), "{:?}", d.w.texts());
    assert_eq!(d.w.texts().iter().filter(|t| *t == "Clients").count(), 2, "at the left and in the list of labels: {:?}", d.w.texts());
    d.w.shot("left-manage");
    d.w.key("Escape");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().page == Page::Mail);
    is(&d, &both, &me);
    // its inbox: that's where one is then
    d.open("Work 1");
    tap(&mut d, "Inbox", true);
    assert_eq!((&d.app().folder, d.app().me(), d.rows().len()), (&Folder::Inbox, other.clone(), 4));
    d.go(Folder::Label(SENT.into()));
    d.name();
    assert_eq!((&d.app().folder, d.app().me(), &d.app().s.active), (&Folder::Inbox, other.clone(), &other));
    tap(&mut d, "All inboxes", true);
    assert_eq!((&d.app().folder, d.app().me()), (&both, other));
}

/// Signing out of either account while a conversation of the other one is open.
#[test]
fn signed_out_of_the_first_one() {
    let both = Folder::Unified(String::new());
    for first in [true, false] {
        let (mut d, _g2) = two_accounts(if first { "gone1" } else { "gone2" }, |s| mails(s, 3), work, |s| s.last_inbox = both.clone());
        let (me, other) = (d.me.clone(), d.app().accts[1].info.email.clone());
        d.open("Work 1");
        d.w.app.acts.push(Act::SignOutNow(!first as usize));
        d.w.run(0.4);
        d.calm();
        let (left, rows) = if first { (&other, 4) } else { (&me, 3) };
        assert_eq!((&d.app().folder, &d.app().me(), &d.app().s.active, d.app().home_cur, d.rows().len()), (&Folder::All, left, left, 0, rows));
    }
}

/// A long combined inbox: page after page, each mailbox's mail where its date puts it.
#[test]
fn pages_of_both() {
    let (mut d, _g2) = two_accounts(
        "long",
        |s| mails(s, 90),
        |s| {
            for k in 0..70 {
                let m = s.mail_from("Colleague <c@work.com>", &format!("Work {k}"), "x", None, &["INBOX"], 2 * k + 1);
                s.mail.iter_mut().find(|x| x.id == m.id).unwrap().date -= 30_000;
            }
        },
        |_| {},
    );
    d.w.tap("All inboxes");
    d.w.run(0.3);
    d.calm();
    let mut all = d.rows();
    assert_eq!(all.len(), 50);
    for _ in 0..3 {
        d.w.click(pos2(1356.0, 90.0));
        d.w.run(0.3);
        d.calm();
        all.extend(d.rows());
    }
    let mut want: Vec<(i64, String)> = (0..90).map(|k| (2 * (k + 1), format!("Subject {k}"))).chain((0..70).map(|k| (2 * (2 * k + 1) + 1, format!("Work {k}")))).collect();
    want.sort();
    assert_eq!(all.len(), 160);
    assert_eq!(all, want.into_iter().map(|w| w.1).collect::<Vec<_>>());
    // and back again
    d.w.click(pos2(1312.0, 90.0));
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), all[100..150]);
}

/// A message being written goes on being that while one looks at another account; its sender can
/// be changed, and then the draft moves, too.
#[test]
fn written_from_the_other_address() {
    let (mut d, g2) = two_accounts("from", |s| mails(s, 3), work, |s| {
        s.undo_send = 0;
        s.signature.insert("dana.from@gmail.com".into(), "Dana".into());
        s.signature.insert("work.from@gmail.com".into(), "Dana Levi, Sales".into());
    });
    d.write_to("ron@x.com", "Offer");
    d.w.write("Good morning");
    let me = d.w.app.composes[0].id;
    let f = d.file("offer.txt", b"what it costs");
    d.w.drop_files(vec![f]);
    d.w.run(6.0);
    d.calm();
    let here = d.g.now().drafts.len();
    assert_eq!((here, g2.now().drafts.len()), (1, 0));
    // looking something up in the other account meanwhile
    d.w.click(OTHER);
    d.w.run(0.4);
    d.calm();
    assert_eq!(d.app().me(), "work.from@gmail.com");
    assert!(d.w.sees("Good morning") && d.rows().contains(&"Work 0".to_string()));
    d.w.shot("from-before");
    // the sender: a click on it lists the addresses
    d.w.tap("Offer");
    d.w.run(0.3);
    let to = d.w.seen().into_iter().filter(|t| t.0.contains("Dana Levi") && t.1.left() > 840.0 && t.1.top() > 340.0).map(|t| t.1.center()).next();
    let from = to.expect("From: Dana Levi");
    d.w.click(from);
    d.w.run(0.4);
    d.w.shot("from-menu");
    d.w.tap("work.from@gmail.com");
    d.w.run(0.4);
    let c = d.app().composes.iter().find(|c| c.id == me).unwrap();
    assert_eq!(c.from.email, "work.from@gmail.com");
    assert!(c.body.contains("Dana Levi, Sales") && c.body.starts_with("Good morning"), "{:?}", c.body);
    d.w.run(6.0);
    d.calm();
    let left = d.g.now().drafts.values().filter(|m| !m.has("TRASH")).count();
    assert_eq!((left, g2.now().drafts.len()), (0, 1), "the draft moved");
    d.w.shot("from-after");
    d.w.key("ctrl+Enter");
    d.gone();
    let (sent, drafts) = (g2.now().sent().len(), 0);
    assert_eq!((d.sent().len(), sent, g2.now().drafts.len()), (0, 1, drafts));
    let m = g2.now().sent()[0].read();
    assert_eq!((m.from.email.as_str(), m.attachments[0].filename.as_str()), ("work.from@gmail.com", "offer.txt"));
    assert!(m.text.unwrap().contains("Dana Levi, Sales"));
}

/// Sent, and at once to the other account: it goes out all the same, and can be taken back there.
#[test]
fn sent_while_switching() {
    let (mut d, g2) = two_accounts("switch", |s| mails(s, 3), work, |s| s.undo_send = 20);
    d.write_to("ron@x.com", "One");
    d.w.write("first");
    d.w.key("ctrl+Enter");
    d.w.key("ctrl+2");
    d.w.run(1.0);
    assert_eq!(d.app().me(), "work.switch@gmail.com");
    assert!(d.w.sees("Undo"), "{}", d.w.toast());
    d.w.tap("Undo");
    d.w.run(1.0);
    assert_eq!(d.app().composes.len(), 1);
    assert_eq!((d.app().composes[0].from.email.as_str(), d.app().composes[0].body.as_str()), ("dana.switch@gmail.com", "first"));
    d.w.write(" of two");
    d.w.key("ctrl+Enter");
    d.w.run(0.2);
    d.w.key("ctrl+1");
    d.w.run(0.2);
    d.w.key("ctrl+2");
    d.gone();
    assert_eq!((d.sent().len(), g2.now().sent().len()), (1, 0));
    // "View message" goes to the account it's in
    d.w.tap("View message");
    d.w.run(0.3);
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.calm();
    assert_eq!(d.app().me(), "dana.switch@gmail.com");
    assert!(d.w.sees("first of two"));
}

/// One account's sign-in has ended: the other goes on, and what's to be done is said.
#[test]
fn one_is_signed_out() {
    let (mut d, g2) = two_accounts("out", |s| mails(s, 3), work, |_| {});
    let work = |d: &Desk| d.app().accts.iter().position(|a| a.info.email == "work.out@gmail.com").unwrap();
    g2.now().signed_out = true;
    // (noticed by itself, also while the other one is on screen)
    assert!(d.w.until(70.0, |a| a.accts[1].signed_out()));
    d.w.run(0.3);
    assert!(d.w.sees("!"));
    d.w.tap("All inboxes");
    d.w.run(0.5);
    d.calm();
    assert_eq!(d.rows(), ["Subject 0", "Subject 1", "Subject 2"]);
    assert!(d.w.sees("work.out@gmail.com is signed out: no new mail from there."), "{:?}", d.w.texts());
    d.w.shot("one-out");
    // what it did ask for: Google isn't bothered with a dead sign-in again and again
    let was = g2.now().log.len();
    d.w.run(60.0);
    assert!(g2.now().log.len() <= was + 16, "{:?}", &g2.now().log[was..]);
    d.w.click(OTHER);
    d.w.run(1.0);
    assert!(d.w.sees("work.out@gmail.com: please sign in again.") && d.w.sees("Sign in"), "{:?}", d.w.texts());
    d.w.shot("signed-out-account");
    d.w.key("ctrl+1");
    d.w.run(0.5);
    d.w.tap("Dana Levi");
    d.w.run(0.6);
    assert!(d.w.sees("Signed out"));
    d.w.shot("signed-out-menu");
    d.w.key("Escape");
    d.w.run(1.2);
    // signed in to it again, from the combined inbox: that's where one stays
    d.w.tap("All inboxes");
    d.w.run(0.5);
    g2.now().signed_out = false;
    g2.now().mail_from("Boss <boss@work.com>", "Where are you?", "hello?", None, &["INBOX", "UNREAD"], 0);
    let i = work(&d);
    let info = d.app().accts[i].info.clone();
    d.w.app.signed_in(info, g2.api());
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.w.said(), "Signed in as work.out@gmail.com.");
    assert!(d.app().folder.is_unified());
    assert_eq!((d.rows().len(), d.rows()[0].as_str()), (8, "Where are you?"));
    assert!(!d.w.sees("work.out@gmail.com is signed out: no new mail from there."));
    // both at once: after the first, the second is offered
    (d.g.now().signed_out, g2.now().signed_out) = (true, true);
    assert!(d.w.until(30.0, |a| a.accts.iter().all(|a| a.signed_out())));
    d.w.run(1.0);
    assert!(d.w.sees("dana.out@gmail.com and work.out@gmail.com are signed out: no new mail from there."), "{:?}", d.w.texts());
    d.w.shot("both-out");
    d.g.now().signed_out = false;
    let (info, api) = (d.app().accts[0].info.clone(), d.g.api());
    d.w.app.signed_in(info, api);
    d.w.run(0.5);
    assert_eq!(d.w.toast(), "Signed in as dana.out@gmail.com. work.out@gmail.com is signed out, too.");
    assert!(d.app().toasts.last().is_some_and(|t| t.act.as_ref().is_some_and(|a| a.0 == "Sign in" && matches!(&a.1, Act::SignInAs(e) if e == "work.out@gmail.com"))));
    d.w.shot("next-one");
}

/// Started without a connection (or it breaks off): what's missing comes by itself later.
#[test]
fn started_offline() {
    let mut d = starting("late", |s| {
        mails(s, 5);
        s.offline = true;
    }, |_| {});
    d.w.until_seen(12.0, "There's no connection to Gmail.");
    d.w.until_seen(12.0, "Try again");
    d.w.shot("started-offline");
    d.g.now().offline = false;
    d.w.until_seen(12.0, "Subject 0");
    d.calm();
    assert_eq!((d.rows().len(), d.app().accts[0].error.clone()), (5, None));
    assert!(!d.app().accts[0].labels.is_empty(), "the labels, too");
    assert!(!d.w.sees("Try again"));
    // a conversation opened while there's none
    d.g.now().offline = true;
    d.w.tap("Subject 2");
    d.w.until_seen(12.0, "There's no connection to Gmail.");
    d.w.shot("opened-offline");
    d.g.now().offline = false;
    d.w.until_seen(12.0, "Text of mail 2.");
    // a folder
    d.g.now().offline = true;
    d.w.tap("Sent");
    d.w.until_seen(12.0, "Try again");
    d.g.now().offline = false;
    assert!(d.w.until(12.0, |a| a.list().is_some_and(|l| l.loaded && l.error.is_none())));
    // Gmail in trouble: not asked every moment
    d.go(Folder::Inbox);
    d.calm();
    d.g.trouble("messages?", &vec![crate::fake::Trouble::Status(500, "Backend Error"); 200]);
    d.g.trouble("threads?", &vec![crate::fake::Trouble::Status(500, "Backend Error"); 200]);
    d.w.tap("Starred");
    d.w.until_seen(120.0, "Gmail has trouble at the moment. Please try again in a while.");
    d.w.shot("trouble");
    let was = d.g.now().log.len();
    d.w.run(60.0);
    let n = d.g.now().log[was..].iter().filter(|l| l.contains("threads?") || l.contains("messages?")).count();
    assert!((1..40).contains(&n), "asked {n} times in a minute");
    d.g.now().trouble.clear();
    d.w.tap("Try again");
    assert!(d.w.until(60.0, |a| a.list().is_some_and(|l| l.loaded && !l.loading && l.error.is_none())));
    d.w.run(0.5);
    assert!(d.w.sees("No starred messages."), "{:?}", d.w.texts());
}

/// Signing out of an account that isn't on screen leaves the one that is.
#[test]
fn signed_out_of_the_other() {
    let (mut d, _g2) = two_accounts("leave", |s| mails(s, 3), work, |_| {});
    d.go(Folder::Inbox);
    d.w.app.acts.push(Act::SignOut(1));
    d.w.run(0.4);
    assert!(matches!(d.app().popup, Some(Popup::Confirm { .. })));
    d.w.shot("sign-out");
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert_eq!(d.app().accts.len(), 2);
    d.w.app.acts.push(Act::SignOut(1));
    d.w.run(0.4);
    d.w.tap("Sign out");
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().accts.len(), d.app().me(), d.app().folder.clone()), (1, d.me.clone(), Folder::Inbox));
    assert_eq!(d.rows().len(), 3);
    assert!(!d.w.sees("All inboxes") && d.w.sees("Inbox"));
}

/// ... and out of the second-to-last one with the combined inbox on screen: there isn't one any more.
#[test]
fn signed_out_with_both_on_screen() {
    let (mut d, _g2) = two_accounts("last", |s| mails(s, 3), work, |_| {});
    d.w.tap("All inboxes");
    d.w.run(0.3);
    d.calm();
    d.w.app.acts.push(Act::SignOutNow(1));
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().folder.clone(), d.rows().len()), (Folder::All, 3));
}

/// A click on a notification, whatever is on screen then.
#[test]
fn a_notification_is_clicked() {
    let (mut d, g2) = two_accounts("click", |s| mails(s, 3), work, |_| {});
    let other = d.app().accts[1].info.email.clone();
    // in the middle of writing: that stays, and the new mail is there though no list has it yet
    d.write_to("ron@x.com", "Half");
    d.w.write("written");
    let m = g2.now().mail_from("Boss <boss@work.com>", "Urgent", "come here", None, &["INBOX", "UNREAD"], 0);
    d.w.app.asked_for(&other, &m.thread);
    d.w.until_seen(10.0, "come here");
    d.calm();
    d.w.run(1.0);
    d.calm();
    assert_eq!((d.app().me(), d.app().composes.len(), labels(&g2, "Urgent").as_str()), (other.clone(), 1, "INBOX"));
    assert!(d.w.sees("written"));
    d.w.shot("notification");
    // the trash is on screen: it isn't only what's in there of it
    d.go(Folder::Label(TRASH.into()));
    d.w.app.asked_for(&other, &m.thread);
    d.w.run(0.5);
    d.calm();
    assert!(d.w.sees("come here"));
    d.w.key("Escape");
    // settings, a dialog
    d.w.app.acts.push(Act::Settings);
    d.w.run(0.5);
    let me = d.me.clone();
    let id = d.g.now().mail.iter().find(|m| m.read().subject == "Subject 1").unwrap().thread.clone();
    d.w.app.popup = Some(Popup::Outbox);
    d.w.app.asked_for(&me, &id);
    d.w.until_seen(10.0, "Text of mail 1.");
    d.w.run(1.2);
    assert!(d.app().popup.is_none() && d.app().me() == me);
    // one only about the account
    d.w.app.asked_for(&other, "");
    d.w.run(0.5);
    d.calm();
    assert_eq!((d.app().me(), d.app().open.clone(), d.rows()[0].as_str()), (other.clone(), None, "Urgent"));
    // from an account that isn't here any more
    d.w.app.asked_for("nobody@gmail.com", &id);
    d.w.run(0.5);
    assert_eq!(d.app().open, None);
    // the combined inbox stays behind the conversation
    d.w.tap("All inboxes");
    d.w.run(0.3);
    d.calm();
    let i = d.app().idx_of(&me).unwrap();
    d.w.app.cur = i;
    d.w.app.asked_for(&me, &id);
    d.w.run(0.5);
    d.calm();
    assert!(d.w.sees("Text of mail 1.") && d.app().folder.is_unified());
}
