//! The rest of the whole app against the stand-in (see apptest.rs): what the other files leave
//! out, found by looking at which parts of the program no test had ever run.

use crate::apptest::{Desk, desk, mails, two_accounts};
use crate::apptest_menus::label;
use crate::fake::Trouble::*;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{Event, Modifiers, PointerButton, pos2};

impl Desk {
    /// What it says once it's done.
    fn told_then(&mut self) -> String {
        self.w.run(0.1);
        assert!(self.w.until(30.0, |a| a.hub.busy.load(std::sync::atomic::Ordering::SeqCst) == 0));
        self.w.run(0.2);
        let said = self.w.toast();
        self.calm();
        said
    }

    /// Until Gmail has everything that was sent, and only the time for "Undo" goes on.
    fn on_its_way(&mut self) {
        assert!(self.w.until(30.0, |a| a.sends.iter().all(|s| matches!(s.at, crate::sending::State::Ready(_)))), "{:?}", self.w.toast());
        self.w.run(0.2);
    }

    /// One of the buttons at the side of the mouse.
    fn side(&mut self, button: PointerButton) {
        for pressed in [true, false] {
            self.w.frame(vec![Event::PointerButton { pos: pos2(800.0, 600.0), button, pressed, modifiers: Modifiers::NONE }]);
        }
        self.w.run(0.4);
    }
}

// ---------------------------------------------------------------------- by keyboard

/// "*" and a letter: all, none, read, unread, starred, not starred.
#[test]
fn checked_by_keys() {
    let mut d = desk(
        "restcheck",
        |s| {
            mails(s, 6);
            s.mail_from("Ron <ron@x.com>", "A star", "x", None, &["INBOX", "STARRED"], 9);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    for (key, n) in [('a', 7), ('n', 0), ('u', 2), ('r', 5), ('s', 1), ('t', 6)] {
        d.sign("*");
        d.w.press(key);
        d.w.run(0.1);
        assert_eq!(d.app().selected.len(), n, "* {key}");
    }
    // a while later the letter is only itself
    d.sign("*");
    d.w.run(2.0);
    d.w.press('a');
    assert_eq!(d.app().selected.len(), 6);
    // and with another letter it's nothing
    d.sign("*");
    d.w.press('c');
    d.w.run(0.5);
    assert_eq!((d.app().selected.len(), d.app().composes.len()), (6, 1));
}

/// "y" takes a conversation out of what's shown: the inbox, the stars, a label, the trash.
#[test]
fn out_of_this_view() {
    let mut d = desk(
        "resty",
        |s| {
            label(s, "Label_5", "Work");
            s.mail_from("Ron <ron@x.com>", "One", "x", None, &["INBOX", "Label_5", "STARRED", "IMPORTANT"], 1);
            s.mail_from("Ron <ron@x.com>", "Two", "x", None, &["TRASH"], 2);
            s.mail_from("Ron <ron@x.com>", "Three", "x", None, &["SPAM"], 3);
        },
        |_| {},
    );
    let l = |id: &str| Folder::Label(id.into());
    for (view, subject, said, left) in [
        (Folder::All, "One", "", "IMPORTANT,INBOX,Label_5,STARRED"),
        (l("Label_5"), "One", "Removed from \"Work\".", "IMPORTANT,INBOX,STARRED"),
        (l(STARRED), "One", "Removed from \"Starred\".", "IMPORTANT,INBOX"),
        (l(IMPORTANT), "One", "Removed from \"Important\".", "INBOX"),
        (Folder::Inbox, "One", "Conversation archived.", ""),
        (l(SPAM), "Three", "", "SPAM"),
        (l(TRASH), "Two", "Conversation moved to Inbox.", "INBOX"),
    ] {
        d.go(view.clone());
        d.w.app.cursor = Some(0);
        let was = d.w.said().to_string();
        d.w.press('y');
        d.w.run(0.3);
        let now = d.w.said().to_string();
        d.calm();
        assert_eq!((d.labels(subject).as_str(), if now == was { "" } else { now.as_str() }), (left, said), "{view:?}");
        assert_eq!(d.rows().contains(&subject.to_string()), said.is_empty(), "{view:?}");
    }
    // taken back
    d.go(l(TRASH));
    d.go(Folder::Inbox);
    d.w.app.cursor = Some(0);
    d.w.press('y');
    d.w.run(0.3);
    d.w.press('z');
    d.told_then();
    assert_eq!(d.labels("Two"), "INBOX");
    assert_eq!(d.rows(), ["Two"]);
}

#[test]
fn with_ctrl() {
    let (mut d, _g2) = two_accounts("restctrl", |s| mails(s, 3), |s| drop(s.mail_from("Boss <boss@work.com>", "Numbers", "By Monday.", None, &["INBOX"], 3)), |_| {});
    // the other account, and one that isn't there
    d.w.key("ctrl+Num2");
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().cur, d.rows()), (1, vec!["Numbers".to_string()]));
    for n in 3..10 {
        d.w.key(&format!("ctrl+Num{n}"));
    }
    d.w.run(0.3);
    assert_eq!(d.app().cur, 1);
    d.w.key("ctrl+Num1");
    d.w.run(0.4);
    d.calm();
    assert_eq!(d.app().cur, 0);
    // both inboxes together
    d.w.press('g');
    d.w.press('u');
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().folder.clone(), d.rows().len()), (Folder::Unified(String::new()), 4));
    // looked at again
    d.w.press('g');
    d.w.press('a');
    d.w.run(0.4);
    d.calm();
    let was = d.g.asked("");
    d.w.key("ctrl+R");
    d.calm();
    assert!(d.g.asked("") > was);
    // a new message
    d.w.key("ctrl+N");
    d.w.run(0.6);
    assert_eq!(d.app().composes.len(), 1);
}

/// The buttons at the side of the mouse: they close what's in front first.
#[test]
fn back_by_mouse() {
    let mut d = desk("restside", |s| drop(s.mail_with("Ron <ron@x.com>", "Files", &[("text/plain", "notes.txt", b"some notes")], &["INBOX"], 3)), |_| {});
    d.open("Files");
    d.view("notes.txt", "some notes");
    d.side(PointerButton::Extra1);
    assert!(d.app().preview.is_none() && d.app().open.is_some());
    d.sign("?");
    assert_eq!(d.popup_kind(), "other");
    d.side(PointerButton::Extra1);
    assert!(d.app().popup.is_none() && d.app().open.is_some());
    d.side(PointerButton::Extra1);
    assert!(d.app().open.is_none());
    d.side(PointerButton::Extra2);
    d.calm();
    assert!(d.app().open.is_some());
}

/// In the trash "#" and Delete are for good.
#[test]
fn deleted_by_key() {
    let mut d = desk(
        "resthash",
        |s| {
            for k in 0..3 {
                s.mail_from("Old <old@x.com>", &format!("Old {k}"), "x", None, &["TRASH"], k + 1);
            }
        },
        |_| {},
    );
    d.go(Folder::Label(TRASH.into()));
    d.w.app.cursor = Some(1);
    d.sign("#");
    assert_eq!(d.told_then(), "Conversation deleted forever.");
    assert_eq!((d.rows(), d.g.now().mail.len()), (vec!["Old 0".to_string(), "Old 2".into()], 2));
    d.w.key("ctrl+A");
    d.w.key("Escape");
    d.sign("*");
    d.w.press('a');
    d.w.key("Delete");
    assert_eq!(d.told_then(), "2 conversations deleted forever.");
    assert!(d.g.now().mail.is_empty() && d.rows().is_empty());
}

// ---------------------------------------------------------------------- labels, all read

#[test]
fn labels_that_go_wrong() {
    let mut d = desk(
        "restlabels",
        |s| {
            label(s, "Label_5", "Work");
            s.mail_from("Ron <ron@x.com>", "One", "x", None, &["INBOX", "Label_5"], 1);
            s.mail_from("Ron <ron@x.com>", "Two", "x", None, &["INBOX"], 2);
        },
        |_| {},
    );
    // a new one with a name that's taken by now
    d.g.trouble("labels", &[Status(409, "Label name exists or conflicts")]);
    let plus = d.w.at(icon::ADD);
    d.w.click(plus);
    d.w.run(0.4);
    assert_eq!(d.popup_kind(), "new label");
    d.w.write("Trips");
    d.w.tap("Create");
    assert_eq!(d.told_then(), "Couldn't create the label. There's already a label with that name.");
    assert_eq!(d.app().accts[0].labels.iter().filter(|l| l.name == "Trips").count(), 0);
    // the label that's being looked at is deleted
    let work = Folder::Label("Label_5".into());
    d.go(work.clone());
    assert_eq!(d.rows(), ["One"]);
    d.w.app.acts.push(crate::app::Act::DeleteLabel("Label_5".into()));
    assert_eq!(d.told_then(), "Label \"Work\" deleted.");
    assert_eq!((d.app().folder.clone(), d.rows()), (Folder::All, vec!["One".to_string(), "Two".into()]));
    assert_eq!((d.labels("One").as_str(), d.g.now().labels.iter().any(|l| l["name"] == "Work")), ("INBOX", false));
    assert!(!d.w.texts().iter().any(|t| t == "Work"), "{:?}", d.w.texts());
}

#[test]
fn a_label_that_stays() {
    let mut d = desk(
        "restlabel2",
        |s| {
            label(s, "Label_5", "Work");
            s.mail_from("Ron <ron@x.com>", "One", "x", None, &["INBOX", "Label_5"], 1);
        },
        |_| {},
    );
    // Gmail doesn't do it: it's there again, and one is told
    d.g.trouble("labels/Label_5", &[Status(400, "Precondition check failed.")]);
    d.w.app.acts.push(crate::app::Act::DeleteLabel("Label_5".into()));
    d.w.run(0.3);
    d.calm();
    assert!(d.w.said().starts_with("Couldn't delete the label: "), "{}", d.w.said());
    assert!(d.w.sees("Work") && d.app().accts[0].labels.iter().any(|l| l.name == "Work"), "{:?}", d.w.texts());
    // somebody else deleted it a moment ago: that's what was wanted
    let said = "Label \"Work\" deleted.";
    d.g.trouble("labels/Label_5", &[Status(404, "Requested entity was not found.")]);
    d.w.app.acts.push(crate::app::Act::DeleteLabel("Label_5".into()));
    assert_eq!(d.told_then(), said);
    d.w.run(0.3);
    assert_eq!(d.w.said(), said);
}

#[test]
fn everything_is_read() {
    let mut d = desk("restread", |s| mails(s, 4), |_| {});
    d.go(Folder::Inbox);
    let mark = |d: &mut Desk| {
        d.w.app.acts.push(crate::app::Act::MarkAllRead);
        d.told_then();
        d.w.said().to_string()
    };
    // it doesn't work
    d.g.trouble("messages", &[Status(400, "Precondition check failed."); 3]);
    let said = mark(&mut d);
    assert!(said.starts_with("Couldn't mark everything as read: "), "{said}");
    d.g.now().trouble.clear();
    assert_eq!(mark(&mut d), "2 conversations marked as read.");
    assert_eq!(mark(&mut d), "Everything is read already.");
    let id = d.row("Subject 2").unwrap().id;
    d.g.now().relabel(&id, &["UNREAD"], &[]);
    d.w.key("F5");
    d.calm();
    assert_eq!(mark(&mut d), "Conversation marked as read.");
    assert!(d.g.now().mail.iter().all(|m| !m.has("UNREAD")));
}

/// In all the inboxes together, and one account doesn't do it.
#[test]
fn everything_but_one() {
    let (mut d, g2) = two_accounts("restread2", |s| mails(s, 4), |s| drop(s.mail_from("Boss <boss@work.com>", "Numbers", "By Monday.", None, &["INBOX", "UNREAD"], 3)), |_| {});
    d.go(Folder::Unified(String::new()));
    g2.trouble("messages", &[Status(400, "Precondition check failed."); 3]);
    d.w.app.acts.push(crate::app::Act::MarkAllRead);
    let said = d.told_then();
    assert!(said.starts_with("2 conversations marked as read. Not everywhere: Gmail's answer was: 400"), "{said}");
    g2.now().trouble.clear();
    d.w.app.acts.push(crate::app::Act::MarkAllRead);
    assert_eq!(d.told_then(), "Conversation marked as read.");
    assert!([&d.g, &g2].iter().all(|g| g.now().mail.iter().all(|m| !m.has("UNREAD"))));
}

// ---------------------------------------------------------------------- signing out

#[test]
fn signing_out() {
    // (on a slow connection it all takes longer, and the messages must still be there)
    let undo = if std::env::var_os("GM_JITTER").is_some() { 30 } else { 12 };
    let (mut d, _g2) = two_accounts("restout", |s| mails(s, 3), |s| drop(s.mail_from("Boss <boss@work.com>", "Numbers", "By Monday.", None, &["INBOX"], 3)), move |s| s.undo_send = undo);
    let ask = |d: &mut Desk| {
        d.w.app.acts.push(crate::app::Act::SignOut(0));
        d.w.run(0.4);
        d.w.texts().iter().find(|t| t.starts_with("Sign out of dana")).cloned().unwrap_or_else(|| panic!("{:?}", d.w.texts()))
    };
    let says = |d: &mut Desk, what: &str| {
        let t = ask(d);
        assert!(t.contains(what), "{t:?} doesn't say {what:?}");
        d.w.tap("Cancel");
        d.w.run(1.2);
    };
    says(&mut d, "Its notifications stop too.");
    d.write_to("ron@x.com", "First");
    d.w.write("x");
    says(&mut d, "You're still writing a message from this account.");
    d.w.click(pos2(800.0, 90.0));
    d.write_to("ron@x.com", "Second");
    d.w.write("x");
    says(&mut d, "You're still writing 2 messages from this account.");
    d.w.shot("sign-out-writing");
    d.w.key("ctrl+Enter");
    d.w.run(0.6);
    says(&mut d, "There are 2 messages from this account that aren't sent yet.");
    d.w.until_seen(20.0, "First ");
    d.w.click(d.w.at("First "));
    d.w.run(0.4);
    for c in &mut d.w.app.composes {
        c.focus = 3;
    }
    d.w.run(0.3);
    d.w.key("ctrl+Enter");
    d.w.run(0.6);
    assert_eq!((d.app().composes.len(), d.app().sends.len()), (0, 2));
    says(&mut d, "2 messages from this account aren't sent yet.");
    // done: only the other account is left, and what wasn't sent is kept
    ask(&mut d);
    d.w.tap("Sign out");
    d.w.run(0.6);
    d.calm();
    assert_eq!((d.app().accts.len(), d.app().accts[0].info.name.as_str(), d.app().s.accounts.len()), (1, "Dana at work", 1));
    assert_eq!((d.w.said(), d.rows()), (format!("Signed out of {}.", d.me).as_str(), vec!["Numbers".to_string()]));
    assert_eq!((d.app().sends.len(), d.app().store.all().len(), d.sent().len()), (2, 2, 0));
    assert!(d.app().sends.iter().all(|s| s.waits()), "{:?}", d.w.texts());
    d.w.tap("Outbox");
    d.w.run(0.4);
    d.w.shot("outbox-signed-out");
    let texts = d.w.texts();
    assert!(texts.iter().filter(|t| *t == &format!("{} is signed out", d.me)).count() == 2 && d.w.sees("Second") && d.w.sees("First"), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("so the message waits here")), "one was asked before");
    d.w.key("Escape");
    d.w.run(1.2);
    // the last one: back to the beginning
    d.w.app.acts.push(crate::app::Act::SignOut(0));
    d.w.run(0.4);
    d.w.tap("Sign out");
    d.w.run(1.2);
    assert!(d.app().accts.is_empty() && d.w.sees("Sign in with Google"), "{:?}", d.w.texts());
    d.w.shot("signed-out-of-all");
    // the time for "Undo" is over: they still wait, and nothing pops up
    let said = d.w.said().to_string();
    assert!(d.w.until(40.0, |a| a.sends.iter().all(|s| matches!(&s.at, crate::sending::State::Waiting(_, at) if *at > 0))));
    d.w.run(0.5);
    assert_eq!((d.w.said(), d.sent().len(), d.app().store.all().len()), (said.as_str(), 0, 2));
}

// ---------------------------------------------------------------------- links and files

#[test]
fn links_and_files_that_fail() {
    let mut d = desk(
        "restlinks",
        |s| {
            s.page("Ron <ron@x.com>", "Links", "<a href='www.example.com/a'>Short</a> <a href='https://example.com/b'>Long</a> <a href='tel:+972-3-555-1234'>Call</a> <a href='file:///C:/a.txt'>File</a> <a href='javascript:alert(1)'>Bad</a> <a href='MAILTO:noa@x.com?subject=Hi%20there'>Write</a>", &["INBOX"], 1);
            s.mail_with("Ron <ron@x.com>", "Files", &[("application/zip", "all.zip", &vec![7u8; 40_000])], &["INBOX"], 3);
        },
        |_| {},
    );
    d.open("Links");
    for (word, to) in [("Short", "http://www.example.com/a"), ("Long", "https://example.com/b"), ("Call", "tel:+97235551234"), ("File", ""), ("Bad", "")] {
        let p = d.w.word(word);
        d.w.click(p);
        d.w.run(0.2);
        assert_eq!(d.w.launched(if to.is_empty() { "file:" } else { to }), to, "{word}");
    }
    // a mail address is a message to it
    let p = d.w.word("Write");
    d.w.click(p);
    d.w.run(0.6);
    assert_eq!((d.compose().to.list[0].email.as_str(), d.compose().subject.as_str()), ("noa@x.com", "Hi there"));
    d.w.key("Escape");
    d.w.run(1.2);
    d.w.click(pos2(800.0, 90.0));
    d.w.press('u');
    d.w.run(0.5);
    // a file that Gmail doesn't give
    d.open("Files");
    d.g.trouble("attachments", &[Status(404, "Requested entity was not found."); 4]);
    d.w.tap("all.zip");
    d.calm();
    d.w.shot("file-fails");
    assert_eq!(d.w.said(), "Couldn't save \u{2068}all.zip\u{2069}: it isn't in Gmail any more.");
    // opened with Windows' own app
    d.tile("all.zip");
    d.calm();
    assert_eq!(d.w.said(), "Couldn't get the file. It isn't in Gmail any more.");
    d.g.now().trouble.clear();
    d.tile("all.zip");
    d.calm();
    assert!(d.w.launched("all.zip").ends_with("all.zip"));
}

// ---------------------------------------------------------------- answered on its way

/// A conversation with an answer of one's own that's still in its time for "Undo".
fn just_answered(name: &str) -> Desk {
    let mut d = desk(name, |s| drop(s.mail_from("Ron <ron@x.com>", "Dinner", "Shall we eat at eight?", None, &["INBOX"], 5)), |s| s.undo_send = 20);
    d.go(Folder::Inbox);
    d.open("Dinner");
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("Eight is fine.");
    d.w.key("ctrl+Enter");
    d.w.run(0.6);
    assert!(d.app().sends.len() == 1 && d.sent().is_empty() && d.w.sees("Eight is fine."), "it's in the conversation at once");
    d
}

impl Desk {
    /// What answers what: each sent mail's text, and the text of the one it's an answer to.
    fn chain(&self) -> Vec<(String, String)> {
        let line = |m: &Message| m.text.as_deref().unwrap_or("").lines().next().unwrap_or("").to_string();
        let all = self.sent();
        all.iter().map(|m| (line(m), all.iter().find(|o| o.message_id == m.in_reply_to).map_or("Ron's".into(), line))).collect()
    }
}

/// With a long time for "Undo" a message can be answered before it's gone: by then it has a name
/// that others know it by.
#[test]
fn answered_on_its_way() {
    let mut d = just_answered("wayanswer");
    d.w.press('r');
    d.w.run(0.5);
    let c = d.app().composes.last().expect("an answer to it");
    assert_eq!((c.to.list[0].email.as_str(), c.answers.starts_with("out:")), ("ron@x.com", true), "to whom that one goes");
    d.w.write("Or half past.");
    // "r" again goes on with the same one
    assert_eq!(d.app().composes.len(), 1);
    assert_eq!(d.sent().len(), 0, "the first one waits for its time");
    d.gone();
    assert!(d.w.until(20.0, |a| a.sends.is_empty()), "Gmail's own copy has come");
    let c = d.app().composes.last().expect("still being written");
    assert!(!c.answers.starts_with("out:") && c.body.starts_with("Or half past."), "{:?}", c.answers);
    d.w.shot("way-answer");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.chain(), [("Eight is fine.".to_string(), "Ron's".to_string()), ("Or half past.".to_string(), "Eight is fine.".to_string())]);
    let all = d.sent();
    assert!(all[1].references.contains(&all[0].message_id) && all[0].thread_id == all[1].thread_id, "{:?}", all[1].references);
    assert_eq!(d.g.now().drafts.len(), 0);
}

/// Both are sent before the first one is gone.
#[test]
fn two_on_their_way() {
    let mut d = just_answered("waytwo");
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("Or half past.");
    d.w.key("ctrl+Enter");
    d.w.run(0.5);
    assert_eq!(d.app().sends.len(), 2);
    d.gone();
    let all = d.sent();
    let texts: Vec<String> = d.chain().into_iter().map(|c| c.0).collect();
    assert_eq!(texts, ["Eight is fine.", "Or half past."], "in the order they were sent in");
    assert_eq!(all[0].thread_id, all[1].thread_id, "in one conversation");
    assert!(d.app().composes.is_empty());
}

/// "Undo" of a message that's being answered.
#[test]
fn unsent_while_answered() {
    // nothing is written in the answer yet: it goes
    let mut d = just_answered("wayundo");
    d.w.press('r');
    d.w.run(0.5);
    assert_eq!(d.app().composes.len(), 1);
    d.w.tap("Undo");
    d.w.run(0.6);
    let texts: Vec<String> = d.app().composes.iter().filter(|c| !c.closing).map(|c| c.body.lines().next().unwrap_or("").to_string()).collect();
    assert_eq!(texts, ["Eight is fine."]);
    assert!(d.app().sends.is_empty());
    // once there's something in it, it stays, and answers what that one did
    d.w.key("ctrl+Enter");
    d.w.run(0.6);
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("Or half past.");
    d.w.tap("Undo");
    d.w.run(0.6);
    let mut texts: Vec<String> = d.app().composes.iter().filter(|c| !c.closing).map(|c| c.body.lines().next().unwrap_or("").to_string()).collect();
    texts.sort();
    assert_eq!(texts, ["Eight is fine.", "Or half past."]);
    d.w.shot("way-undo");
    let ron = d.g.now().mail.iter().find(|m| m.read().subject == "Dinner").unwrap().read();
    for c in &d.app().composes {
        assert_eq!((c.answers.as_str(), c.in_reply_to.as_str()), (ron.id.as_str(), ron.message_id.as_str()), "{:?}", c.body);
    }
}

/// A star before Gmail has the message, and its short menu.
#[test]
fn starred_on_its_way() {
    let mut d = just_answered("waystar");
    let y = d.w.at("Eight is fine.").y;
    let star = |d: &Desk| d.w.seen().into_iter().filter(|t| [icon::STAR, icon::STAR_FILL].contains(&t.0.as_str()) && t.1.left() > 1100.0 && t.1.bottom() < y).next_back().expect("a star");
    assert_eq!(star(&d).0, icon::STAR);
    let p = star(&d).1.center();
    d.w.click(p);
    d.w.run(0.3);
    assert_eq!(star(&d).0, icon::STAR_FILL);
    // the menu has what can be done already
    let menu = d.w.seen().into_iter().filter(|t| t.0 == icon::MORE_V && t.1.left() > 1200.0 && t.1.top() > 130.0 && t.1.bottom() < y).next_back().expect("a menu").1.center();
    d.w.click(menu);
    d.w.run(0.3);
    assert!(d.w.sees("Reply") && d.w.sees("Forward") && d.w.sees("Print"));
    for no in ["Delete this message", "Show original", "Download message", "Mark unread from here", "Report spam"] {
        assert!(!d.w.sees(no), "{no}");
    }
    d.w.shot("way-menu");
    d.w.tap("Print");
    assert!(d.w.until(20.0, |a| a.toasts.iter().any(|t| t.text == "Opened in your browser for printing.")));
    let page = std::fs::read_to_string(d.w.launched("Dinner.html")).unwrap();
    assert!(page.contains("Eight is fine.") && page.contains("[Quoted text hidden]") && !page.contains("Shall we eat"), "{page}");
    d.gone();
    assert!(d.w.until(20.0, |a| a.sends.is_empty()));
    d.calm();
    assert!(d.sent()[0].has(STARRED), "{:?}", d.sent()[0].labels);
    assert_eq!(star(&d).0, icon::STAR_FILL);
}

/// Forwarding one that's on its way, with its file.
#[test]
fn forwarded_on_its_way() {
    let mut d = desk("wayforward", |s| mails(s, 2), |s| s.undo_send = 12);
    let f = d.file("plan.txt", b"the plan");
    d.write_to("ron@x.com", "Plan");
    d.w.write("Here it is.");
    d.w.drop_files(vec![f]);
    assert!(d.w.until(10.0, |a| a.composes[0].files.len() == 1));
    d.w.key("ctrl+Enter");
    d.on_its_way();
    d.go(Folder::Label(SENT.into()));
    d.open("Plan");
    d.message_menu("Here it is.", "Forward");
    d.w.run(0.5);
    let c = d.app().composes.last().expect("a forward");
    assert_eq!((c.subject.as_str(), c.files.len(), c.files[0].name.as_str(), c.files[0].data.to_vec()), ("Fwd: Plan", 1, "plan.txt", b"the plan".to_vec()));
    d.w.write("noa@x.com");
    d.w.key("Enter");
    d.w.key("ctrl+Enter");
    d.gone();
    let all = d.sent();
    assert_eq!(all.iter().map(|m| (m.to[0].email.as_str(), m.attachments.len())).collect::<Vec<_>>(), [("ron@x.com", 1), ("noa@x.com", 1)]);
}

// ---------------------------------------------------------------- what's drawn

/// egui keeps a picture of all letters it has drawn, and starts it over when it's full. A mail
/// that stays open, and what's being written, has to be laid out again then.
#[test]
fn letters_start_over() {
    let mut d = desk("restletters", |s| drop(s.page("Ron <ron@x.com>", "Letters", &"<p>Some <b>words</b> in <i>several</i> looks, <font size=5>big</font> and <font size=1>small</font>.</p>".repeat(6), &["INBOX"], 5)), |_| {});
    // (as in the app itself)
    d.w.side = 2048;
    d.go(Folder::Inbox);
    d.open("Letters");
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("An answer with some words, ובעברית.\nAnd another line.");
    d.w.run(1.0);
    // (without the cursor, which blinks)
    d.w.click(pos2(800.0, 90.0));
    d.w.run(0.5);
    let look = |d: &Desk| {
        let (w, h, all) = d.w.picture();
        assert_eq!((w, h), (1400, 880));
        all
    };
    let was = look(&d);
    assert!(was.iter().filter(|c| **c != was[500 * 1400 + 700]).count() > 5000, "there are letters");
    let atlas = crate::fonts::atlas(&d.w.ctx);
    let full = |d: &Desk| d.w.ctx.fonts(|f| f.font_atlas_fill_ratio());
    for size in 60..600 {
        if full(&d) > 0.8 {
            break;
        }
        d.w.ctx.fonts_mut(|f| f.layout_no_wrap("abcdefghkmnopqrstuwxyzABCDEFGHKLMNOPQRSTUVWXYZ".into(), egui::FontId::proportional(size as f32), egui::Color32::WHITE));
    }
    assert!(full(&d) > 0.8);
    d.w.run(0.3);
    assert!(full(&d) < 0.2 && crate::fonts::atlas(&d.w.ctx) == atlas + 1);
    d.w.shot("letters");
    let now = look(&d);
    assert_eq!(was.iter().zip(&now).filter(|(a, b)| a != b).count(), 0, "it looks the same");
}

// ---------------------------------------------------------------- sending

/// An address that isn't one, in each of the boxes: the message says so, and the cursor goes back
/// to where it is.
#[test]
fn wrong_in_cc() {
    let mut d = desk("restcc", |s| mails(s, 2), |s| s.undo_send = 0);
    d.write_to("ron@x.com", "Who gets it");
    for (key, name, k) in [("ctrl+shift+C", "Cc", 2), ("ctrl+shift+B", "Bcc", 3)] {
        d.w.key(key);
        d.w.run(0.3);
        d.w.write("noa");
        d.w.key("Tab");
        d.w.key("ctrl+Enter");
        d.w.run(0.4);
        let says = format!("The address \"noa\" in the \"{name}\" field was not recognized. Please make sure that all addresses are properly formed.");
        assert!(d.w.sees(&says), "{:?}", d.w.texts());
        d.w.key("Enter");
        d.w.run(1.2);
        assert!(!d.w.sees(&says) && d.app().composes.len() == 1 && d.sent().is_empty());
        assert_eq!(d.w.ctx.memory(|m| m.focused()), d.compose().ui.boxes[k], "{name}");
        // the wrong one is put right
        d.w.key("Backspace");
        d.w.key("Backspace");
        d.w.write("noa@x.com");
        d.w.key("Enter");
    }
    d.w.shot("rest-cc");
    d.w.key("ctrl+Enter");
    d.gone();
    let m = &d.sent()[0];
    assert_eq!((m.to.len(), m.cc[0].email.as_str(), m.bcc[0].email.as_str()), (1, "noa@x.com", "noa@x.com"));
}

/// "Reply" on a message that's being answered goes on with that answer, and "Reply all" makes it
/// one to all of them.
#[test]
fn answered_once() {
    let mut d = desk(
        "restonce",
        |s| {
            let me = s.me.clone();
            let date = s.clock() - 60_000;
            s.put(&format!("From: Ron <ron@x.com>\r\nTo: {me}, Noa <noa@x.com>\r\nCc: Gil <gil@x.com>\r\nSubject: Trip\r\nMessage-ID: <trip@x.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nWho drives?"), None, &["INBOX"], date);
        },
        |s| s.undo_send = 0,
    );
    d.go(Folder::Inbox);
    d.open("Trip");
    let harmless = pos2(800.0, 90.0);
    let of = |d: &Desk| (d.app().composes.len(), d.compose().to.list.iter().chain(&d.compose().cc.list).map(|a| a.email.clone()).collect::<Vec<_>>(), d.compose().body.lines().next().unwrap_or("").to_string());
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("I do.");
    d.w.click(harmless);
    d.w.run(0.3);
    d.w.press('r');
    d.w.run(0.5);
    assert_eq!(of(&d), (1, vec!["ron@x.com".into()], "I do.".into()));
    assert_eq!(d.w.ctx.memory(|m| m.focused()), d.compose().ui.body_id, "it goes on in the text");
    d.w.click(harmless);
    d.w.run(0.3);
    d.w.press('a');
    d.w.run(0.5);
    assert_eq!(of(&d), (1, vec!["ron@x.com".into(), "noa@x.com".into(), "gil@x.com".into()], "I do.".into()));
    // the draft that's saved has them, too
    d.w.run(4.0);
    d.calm();
    assert_eq!(d.g.now().drafts.values().map(|m| m.read().to.len() + m.read().cc.len()).collect::<Vec<_>>(), [3]);
    // one that's a draft already opens once
    d.w.press('u');
    d.w.key("Escape");
    d.go(Folder::Label(DRAFT.into()));
    d.w.tap("Trip");
    d.calm();
    let n = d.app().composes.len();
    d.go(Folder::Label(DRAFT.into()));
    d.w.tap("Trip");
    d.calm();
    assert_eq!((n, d.app().composes.len()), (1, 1));
}

/// A message with big files: it says how far it is, and it's not uploaded again after every word.
#[test]
fn big_files() {
    let mut d = desk("restbig", |s| mails(s, 2), |s| s.undo_send = 0);
    let f = d.file("big.bin", &vec![7u8; 3 * 1024 * 1024]);
    d.write_to("ron@x.com", "Big one");
    d.w.write("One.");
    d.w.drop_files(vec![f]);
    assert!(d.w.until(20.0, |a| a.composes[0].files.len() == 1 && a.composes[0].ui.saved_at > 0.0 && a.composes[0].dirty_since.is_none() && !a.composes[0].saving), "it's saved");
    let in_gmail = |d: &Desk| d.g.now().drafts.values().map(|m| m.read().text.unwrap_or_default().trim().to_string()).collect::<Vec<_>>();
    let saved = d.app().composes[0].ui.saved_at;
    d.w.write(" Two.");
    d.w.run(12.0);
    assert_eq!(in_gmail(&d), ["One."], "not yet");
    assert!(d.app().composes[0].kept, "but it's on this PC");
    assert!(d.w.until(30.0, |a| a.composes[0].ui.saved_at > saved + 29.0), "after half a minute it is");
    assert_eq!(in_gmail(&d), ["One. Two."]);
    // how far it is
    d.w.write(" Three.");
    d.g.trouble("/session/", &[Slow(30)]);
    d.w.key("ctrl+Enter");
    let mut said = vec![];
    let ends = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !d.app().sends.iter().all(|s| matches!(s.at, crate::sending::State::Sent(..))) {
        d.w.run(0.0);
        said.push(d.w.toast());
        assert!(std::time::Instant::now() < ends);
    }
    said.dedup();
    let far: Vec<u32> = said.iter().filter_map(|t| t.strip_prefix("Sending… ")?.strip_suffix('%')?.parse().ok()).collect();
    assert!(far.len() > 3 && far.is_sorted(), "{said:?}");
    d.gone();
    let m = &d.sent()[0];
    assert_eq!((m.text.as_deref().map(str::trim), m.attachments[0].size), (Some("One. Two. Three."), 3 * 1024 * 1024));
}

/// Gmail refuses a message while the window is behind others: a notification says so.
#[test]
fn refused_behind_other_windows() {
    let mut d = desk("restbehind", |s| mails(s, 2), |s| s.undo_send = 1);
    d.write_to("ron@x.com", "Refused in the back");
    d.w.write("x");
    d.g.trouble("drafts/send", &[Status(400, "Invalid To header")]);
    d.w.key("ctrl+Enter");
    d.w.front = false;
    assert!(d.w.until(30.0, |a| a.sends.is_empty() && a.composes.len() == 1));
    d.w.run(0.3);
    let said = d.w.launched("Refused in the back");
    assert!(said.starts_with("notification: Your message to ron@x.com wasn't sent"), "{said:?}");
    d.w.front = true;
    d.w.run(0.3);
    assert!(d.w.sees("Your message wasn't sent"));
    d.w.key("Enter");
    d.w.run(1.2);
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);
}

/// Something in the app itself breaks while it's sending: the message is open again.
#[test]
fn it_breaks_while_sending() {
    let mut d = desk("restbreaks", |s| mails(s, 2), |s| s.undo_send = 1);
    d.write_to("ron@x.com", "What breaks it");
    d.w.write("Every word of it.");
    d.w.key("ctrl+Enter");
    assert!(d.w.until(30.0, |a| a.sends.is_empty() && a.composes.len() == 1));
    d.w.run(0.4);
    assert!(d.w.sees("Your message wasn't sent") && d.w.sees("Something went wrong in gmail-rs itself."), "{:?}", d.w.texts());
    d.w.shot("rest-breaks");
    d.w.key("Enter");
    d.w.run(1.2);
    assert_eq!((d.compose().body.as_str(), d.compose().subject.as_str()), ("Every word of it.", "What breaks it"));
    // and it can be sent after a change
    d.w.click(d.w.at("What breaks it"));
    d.w.write("!");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent()[0].text.as_deref().map(str::trim), Some("Every word of it."));
}

/// "Sign in" next to a message that waits in the Outbox.
#[test]
fn sign_in_from_the_outbox() {
    let mut d = desk("restsignin", |s| mails(s, 2), |s| s.undo_send = 0);
    d.g.now().signed_out = true;
    d.write_to("ron@x.com", "Waits for me");
    d.w.write("x");
    d.w.key("ctrl+Enter");
    assert!(d.w.until(30.0, |a| a.sends.iter().any(|s| s.waits())));
    d.w.run(0.4);
    d.w.tap("Outbox");
    d.w.run(0.5);
    d.w.shot("rest-outbox");
    assert!(d.w.sees(&format!("{} is signed out", d.me)), "{:?}", d.w.texts());
    let p = d.w.seen().into_iter().filter(|t| t.0 == "Sign in" && t.1.left() > 500.0 && (200.0..700.0).contains(&t.1.top())).next_back().expect("a button").1.center();
    d.w.click(p);
    d.w.run(0.3);
    assert!(!matches!(d.app().popup, Some(crate::app::Popup::Outbox)));
    // it's sent once that's done
    d.g.now().signed_out = false;
    let info = d.app().accts[0].info.clone();
    d.w.app.signed_in(info, d.g.api());
    d.gone();
    assert_eq!(d.sent().len(), 1);
    assert!(!d.w.sees("Outbox"));
}

// ---------------------------------------------------------------- writing

/// The signature menu, and what's in "More options".
#[test]
fn menus_of_a_message() {
    let mut d = desk(
        "restmenus",
        |s| mails(s, 2),
        |s| {
            let me = s.accounts[0].email.clone();
            s.signature.insert(me, "Dana Levi\nSales".into());
        },
    );
    d.write_to("ron@x.com", "Signed");
    d.w.write("Hello.");
    let me = d.me.clone();
    let signed = |d: &Desk| (d.compose().signed(), d.compose().body.contains("Sales"));
    assert_eq!(signed(&d), (true, true));
    for (item, want) in [("No signature", (false, false)), (me.as_str(), (true, true))] {
        d.w.click(pos2(1129.0, 849.0));
        d.w.run(0.4);
        if want.0 {
            d.w.shot("rest-signature");
        }
        // (the address is at the top right, too)
        let p = d.w.seen().into_iter().filter(|t| t.0 == item && t.1.top() > 500.0).next_back().unwrap_or_else(|| panic!("no {item}")).1.center();
        d.w.click(p);
        d.w.run(0.4);
        assert_eq!(signed(&d), want, "{item}");
        assert!(d.compose().body.starts_with("Hello."));
    }
    // as big as the window, from now on
    let menu = |d: &mut Desk, at: egui::Pos2, item: &str| {
        d.w.click(at);
        d.w.run(0.4);
        d.w.tap(item);
        d.w.run(0.6);
    };
    menu(&mut d, pos2(1159.0, 849.0), "Default to full screen");
    assert!(d.compose().maximized && d.app().s.compose_full);
    d.w.shot("rest-full");
    d.w.key("Escape");
    d.w.run(0.6);
    d.calm();
    d.w.press('c');
    d.w.run(0.6);
    assert!(d.compose().maximized, "the next one is, too");
    let dots = d.w.seen().into_iter().filter(|t| t.0 == icon::MORE_V && t.1.top() > 600.0).next_back().expect("its menu").1.center();
    menu(&mut d, dots, "Default to full screen");
    assert!(!d.compose().maximized && !d.app().s.compose_full);
    // where signatures are made
    d.w.click(pos2(1129.0, 849.0));
    d.w.run(0.4);
    d.w.tap("Manage signatures");
    d.w.run(1.2);
    assert!(d.app().page == crate::app::Page::Settings && d.w.sees("Signature:"));
    assert!(d.compose().minimized);
    d.w.shot("rest-signatures");
}

/// In a small window the row under a message has less room: what's not there is in its menu.
#[test]
fn a_message_in_a_small_window() {
    let mut d = desk("restsmall", |s| drop(s.mail_from("Ron <ron@x.com>", "Small", "Is there room?", None, &["INBOX"], 5)), |s| s.undo_send = 0);
    d.w.resize(620.0, 700.0);
    d.w.run(0.5);
    d.go(Folder::Inbox);
    d.w.click(pos2(390.0, 138.0));
    assert!(d.w.until(20.0, |a| a.shown_now().is_some()));
    d.calm();
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Just enough.");
    d.w.run(0.3);
    d.w.shot("rest-small");
    let bar = d.w.at("Send");
    let dots = d.w.seen().into_iter().filter(|t| t.0 == icon::MORE_V && (t.1.center().y - bar.y).abs() < 14.0).next_back().expect("more").1.center();
    assert!(d.w.seen().iter().all(|t| t.0 != icon::PICTURE || (t.1.center().y - bar.y).abs() > 14.0), "no room for it");
    d.w.click(dots);
    d.w.run(0.4);
    d.w.shot("rest-small-menu");
    for item in ["Insert link", "Formatting options", "Insert photo", "Signature", "Plain text mode", "Print", "Templates"] {
        assert!(d.w.texts().iter().any(|t| t.contains(item)), "{item}: {:?}", d.w.texts());
    }
    d.w.key("Escape");
    d.w.run(0.6);
    d.w.click(d.w.at("Send"));
    d.gone();
    assert_eq!(d.sent().len(), 1);
    // nothing is on top of anything else, however narrow it gets
    for (w, menu) in [(1000.0, false), (720.0, false), (640.0, true), (600.0, true), (560.0, true)] {
        d.w.resize(w, 700.0);
        d.w.run(0.5);
        let r = |t: &(String, egui::Rect)| t.1.left() > 256.0 && t.1.top() < 260.0 && !t.0.is_empty();
        let all: Vec<_> = d.w.seen().into_iter().filter(r).collect();
        for (k, a) in all.iter().enumerate() {
            for b in &all[k + 1..] {
                let both = a.1.shrink(1.0).intersect(b.1.shrink(1.0));
                assert!(!both.is_positive() || a.0 == b.0, "{w}: {:?} is over {:?}", a, b);
            }
        }
        d.w.shot(&format!("rest-small-{w}"));
        // what there's no room for is in ⋮
        assert_eq!(!all.iter().any(|t| t.0 == icon::MOVE), menu, "{w}");
        if menu {
            let dots = all.iter().filter(|t| t.0 == icon::MORE_V && t.1.top() < 110.0).next_back().expect("more").1.center();
            for (item, icon) in [("Labels", icon::BOX), ("Move to", icon::LABEL), ("Snooze", icon::CLOCK)] {
                d.w.click(dots);
                d.w.run(0.4);
                // (the left column has "Labels" as well)
                let p = d.w.seen().into_iter().filter(|t| t.0 == item && t.1.left() > 256.0).next_back().unwrap_or_else(|| panic!("no {item}")).1.center();
                d.w.click(p);
                d.w.run(0.4);
                assert!(d.app().popup.is_some(), "{item} {icon}");
                d.w.shot(&format!("rest-small-{item}"));
                d.w.key("Escape");
                d.w.run(1.2);
                assert!(d.app().popup.is_none() && d.app().open.is_some());
            }
        }
    }
}

/// A wrong word without anything like it.
#[test]
fn a_word_nobody_knows() {
    if !crate::spell::available() {
        return;
    }
    let mut d = desk("restspell", |s| mails(s, 2), |_| {});
    d.write_to("ron@x.com", "Words");
    d.w.write("xqzvkjwq and mispeled words");
    d.w.run(1.0);
    for (word, none) in [("xqzvkjwq", true), ("mispeled", false)] {
        let p = d.w.word(word);
        d.w.right_click(p);
        d.w.run(0.4);
        assert_eq!(d.w.sees("No spelling suggestions"), none, "{word}: {:?}", d.w.texts());
        assert!(d.w.sees("Add to dictionary"));
        d.w.shot(if none { "rest-spell-none" } else { "rest-spell" });
        if !none {
            d.w.tap("misspelled");
        } else {
            d.w.key("Escape");
        }
        d.w.run(0.5);
    }
    assert_eq!(d.compose().body.trim(), "xqzvkjwq and misspelled words");
}

// ---------------------------------------------------------------- lists and mails

/// Everything that's found, not only what's on the page.
#[test]
fn all_that_match() {
    let mut d = desk("restmatch", |s| mails(s, 70), |s| s.page_size = 50);
    d.w.press('/');
    d.w.write("subject");
    d.w.key("Enter");
    d.w.run(0.5);
    d.calm();
    let shown = d.rows().len();
    assert_eq!(shown, 50);
    d.sign("*");
    d.w.press('a');
    d.w.run(0.3);
    assert_eq!(d.app().selected.len(), 50);
    d.w.shot("rest-match");
    d.w.tap("Select all conversations that match this search");
    assert!(d.w.until(20.0, |a| a.all_matching && !a.selecting));
    d.w.run(0.3);
    assert!(d.w.sees("Clear selection"), "{:?}", d.w.texts());
    d.sign("#");
    d.w.run(0.4);
    d.w.shot("rest-match-ask");
    d.w.key("Enter");
    assert!(d.w.until(20.0, |a| a.hub.busy.load(std::sync::atomic::Ordering::SeqCst) == 0));
    d.calm();
    assert_eq!(d.g.now().mail.iter().filter(|m| m.has("TRASH")).count(), 70, "{:?}", d.w.said());
    d.w.press('z');
    d.calm();
    assert!(d.w.until(20.0, |a| a.hub.busy.load(std::sync::atomic::Ordering::SeqCst) == 0));
    d.calm();
    assert_eq!(d.g.now().mail.iter().filter(|m| m.has("TRASH")).count(), 0);
    assert_eq!(d.g.now().mail.iter().filter(|m| m.has("INBOX")).count(), 70);
}

/// A right click on an address in a mail.
#[test]
fn an_address_in_a_mail() {
    let mut d = desk("restaddress", |s| drop(s.page("Ron <ron@x.com>", "Ask her", "<div>Write to <a href=\"mailto:noa@x.com?subject=Hi\">Noa Levi</a> about it.</div>", &["INBOX"], 5)), |_| {});
    d.go(Folder::Inbox);
    d.open("Ask her");
    let p = d.w.word("Noa");
    d.w.right_click(p);
    d.w.run(0.4);
    d.w.shot("rest-address");
    d.w.tap("Copy email address");
    d.w.run(0.4);
    assert_eq!(d.w.copied, "noa@x.com");
    d.w.right_click(p);
    d.w.run(0.4);
    d.w.tap("Write to this address");
    d.w.run(0.6);
    assert_eq!((d.compose().to.list[0].email.as_str(), d.compose().subject.as_str()), ("noa@x.com", "Hi"));
}

/// Tab and Shift+Tab through everything one writes in.
#[test]
fn through_the_fields_and_back() {
    let mut d = desk("resttabs", |s| mails(s, 2), |_| {});
    d.write_to("ron@x.com", "Fields");
    for (key, who) in [("ctrl+shift+C", "cc@x.com"), ("ctrl+shift+B", "bcc@x.com")] {
        d.w.key(key);
        d.w.run(0.3);
        d.w.write(who);
        d.w.key("Enter");
    }
    let at = |d: &Desk| {
        let c = d.compose();
        let f = d.w.ctx.memory(|m| m.focused());
        let names = [("To", c.ui.boxes[1]), ("Cc", c.ui.boxes[2]), ("Bcc", c.ui.boxes[3]), ("Subject", c.ui.subject_id), ("text", c.ui.body_id), ("Send", c.ui.send_id)];
        names.into_iter().find(|n| n.1.is_some() && n.1 == f).map_or("-", |n| n.0)
    };
    assert_eq!(at(&d), "Bcc");
    let mut way = vec![];
    for key in ["Tab", "Tab", "Tab", "shift+Tab", "shift+Tab", "shift+Tab", "shift+Tab", "shift+Tab"] {
        d.w.key(key);
        d.w.run(0.2);
        way.push(at(&d));
    }
    assert_eq!(way, ["Subject", "text", "Send", "text", "Subject", "Bcc", "Cc", "To"]);
    let c = d.compose();
    assert_eq!([&c.to, &c.cc, &c.bcc].map(|p| p.list.iter().map(|a| a.email.as_str()).collect::<Vec<_>>()), [["ron@x.com"], ["cc@x.com"], ["bcc@x.com"]]);
}

/// "View message" right after "Send".
#[test]
fn seen_right_after_sending() {
    let mut d = desk("restview", |s| mails(s, 2), |s| s.undo_send = 20);
    d.write_to("ron@x.com", "Final check");
    d.w.write("Written just now.");
    d.w.key("ctrl+Enter");
    d.on_its_way();
    d.w.tap("View message");
    d.w.run(0.5);
    d.calm();
    let right = |d: &Desk| d.w.find("Final check").is_some_and(|r| r.top() < 170.0) && d.w.sees("Written just now.") && !d.w.sees("(no subject)");
    assert!(right(&d) && d.sent().is_empty(), "{:?}", d.w.texts());
    // Gmail's own conversation has nothing in it
    let id = d.app().open.clone().unwrap();
    d.w.app.accts[0].threads.insert(id.clone(), Thread { id, ..Default::default() });
    d.w.run(0.3);
    assert!(right(&d), "{:?}", d.w.texts());
}
