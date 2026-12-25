//! Lists against the stand-in (see apptest.rs): pages, choosing all that match, reading, muting,
//! and what stays where it is meanwhile.

use crate::app::Popup;
use crate::apptest::{Desk, desk, mails};
use crate::fake::{State, Trouble};
use crate::mail::Folder;
use crate::model::*;
use egui::{Event, pos2};

/// 120 conversations of two messages (the first one read): "Talk 0" is the newest. The inbox has
/// `inbox` of them, the rest is archived.
fn talks(s: &mut State, inbox: usize) {
    for k in 0..120 {
        let at = 10 * (k as i64 + 1);
        let home: &[&str] = if k < inbox { &["INBOX"] } else { &[] };
        let m = s.mail_from(&format!("Person {k} <p{k}@x.com>"), &format!("Talk {k}"), "one", None, home, at + 5);
        let new: Vec<&str> = home.iter().copied().chain(["UNREAD"]).collect();
        s.mail_from(&format!("Person {k} <p{k}@x.com>"), &format!("Re: Talk {k}"), "two", Some(&m.thread), &new, at);
    }
}

impl Desk {
    /// How many conversations have a message with this label.
    fn with(&self, label: &str) -> usize {
        let g = self.g.now();
        let mut t: Vec<&str> = g.mail.iter().filter(|m| m.has(label)).map(|m| m.thread.as_str()).collect();
        t.sort();
        t.dedup();
        t.len()
    }

    /// Every message's labels, in order.
    fn everything(&self) -> Vec<(String, String)> {
        self.g.now().mail.iter().map(|m| (m.id.clone(), { let mut l = m.labels.clone(); l.sort(); l.join(",") })).collect()
    }

    /// The box over the list, and then the link for all that match.
    fn select_all(&mut self, link: &str) {
        self.w.click(pos2(280.0, 90.0));
        self.w.run(0.2);
        self.w.tap(link);
        assert!(self.w.until(20.0, |a| a.all_matching), "{:?}", self.w.toast());
        self.w.run(0.3);
    }

    /// A shortcut that's a sign.
    pub(crate) fn sign(&mut self, s: &str) {
        self.w.frame(vec![Event::Text(s.into())]);
        self.w.run(0.3);
    }
}

#[test]
fn all_that_match() {
    let mut d = desk("all", |s| talks(s, 70), |_| {});
    let was = d.everything();
    d.go(Folder::Inbox);
    assert_eq!((d.rows().len(), d.with("INBOX")), (50, 70));

    // one page only: no question, and nothing of the others
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.2);
    d.w.until_seen(5.0, "All 50 conversations on this page are selected.");
    d.w.shot("page-selected");
    d.w.press('e');
    d.w.run(0.2);
    assert!(d.app().popup.is_none());
    assert_eq!(d.w.toast(), "50 conversations archived.");
    assert!(d.w.until(40.0, |a| a.on_way.is_empty() && a.list().is_some_and(|l| l.threads.len() == 20)));
    assert_eq!(d.with("INBOX"), 20);
    d.w.press('z');
    d.calm();
    assert_eq!(d.everything(), was, "all as it was");

    // all of them: asked about first
    d.select_all("Select all 70 conversations in Inbox");
    d.w.until_seen(5.0, "All 70 conversations in Inbox are selected.");
    assert!(d.w.sees("1–50 of 70"));
    d.w.shot("all-selected");
    d.w.press('e');
    d.w.run(0.4);
    d.w.until_seen(5.0, "This action will affect all 70 conversations in Inbox. Are you sure you want to continue?");
    d.w.shot("confirm-bulk");
    d.w.tap("Cancel");
    d.w.run(1.2);
    d.calm();
    assert_eq!((d.with("INBOX"), d.app().targets().len()), (70, 70), "nothing happened, and they're still selected");
    // (that's no message anybody could send)
    d.w.click(pos2(673.0, 90.0));
    d.w.run(0.3);
    d.w.tap("Forward as attachment");
    d.w.run(0.5);
    assert_eq!((d.w.toast(), d.app().composes.len(), d.app().targets().len()), ("70 conversations are too many for one message. Please select some of them.".to_string(), 0, 70));
    d.w.press('e');
    d.w.run(0.4);
    let units = d.units(|d| {
        d.w.key("Enter");
        d.w.run(0.2);
        assert_eq!(d.w.toast(), "70 conversations archived.");
        d.calm();
    });
    assert_eq!((d.with("INBOX"), d.rows().len(), d.app().selected.len(), d.app().all_matching), (0, 0, 0, false));
    println!("{units} units to archive 70 conversations");
    assert!(units < 400.0, "{units}");
    d.w.press('z');
    d.calm();
    assert_eq!(d.everything(), was, "all as it was");
    assert_eq!(d.rows().len(), 50);
}

/// With a slow connection "Undo" is still there when the change has been made at last, and then for
/// as long as always.
#[test]
fn undo_waits_for_the_change() {
    let mut d = desk("undo_slow", |s| mails(s, 5), |_| {});
    d.go(Folder::Inbox);
    d.w.app.cursor = Some(1);
    d.g.trouble("odify", &[Trouble::Late(4000)]);
    d.w.press('e');
    // (that's 14 seconds for the app, and not yet 4 for the stand-in)
    d.w.run(14.0);
    assert_eq!((d.w.toast().as_str(), d.app().on_way.len(), d.rows().len()), ("Conversation archived.", 1, 4));
    assert!(d.w.until(10.0, |app| app.on_way.is_empty()));
    assert_eq!(d.labels("Subject 1"), "");
    // its ten seconds begin now
    d.w.run(8.0);
    d.w.tap("Undo");
    d.calm();
    assert_eq!((d.labels("Subject 1"), d.rows().len()), ("INBOX".to_string(), 5));
    // (under the mouse it would stay)
    d.w.hover(pos2(800.0, 600.0));
    d.w.app.cursor = Some(1);
    d.w.press('e');
    d.calm();
    assert_eq!(d.w.toast(), "Conversation archived.");
    d.w.run(11.5);
    assert_eq!(d.w.toast(), "");
    // Gmail says no: that's said, and there's nothing to undo
    d.w.press('z');
    d.g.trouble("odify", &[Trouble::Status(400, "Invalid label")]);
    d.w.app.cursor = Some(1);
    d.w.press('e');
    d.calm();
    assert!(d.w.toast().starts_with("Couldn't ") && !d.w.sees("Undo"), "{:?}", d.w.toast());
    assert_eq!((d.app().on_way.len(), d.rows().len()), (0, 4));
}

/// Stars for a whole page, and drafts thrown away in many conversations: that's one request, not
/// one after the other for each of them.
#[test]
fn many_at_once() {
    let mut d = desk(
        "at_once",
        |s| {
            talks(s, 60);
            for k in 0..8 {
                let t = s.mail[2 * k].thread.clone();
                s.draft(&format!("From: <dana.at_once@gmail.com>\r\nTo: <p{k}@x.com>\r\nSubject: Re: Talk {k}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nnot yet"), &t);
            }
        },
        |_| {},
    );
    let changes = |d: &Desk| d.g.asked("odify") + d.g.asked("/trash") + d.g.asked("/untrash");
    let was = d.everything();
    d.go(Folder::Inbox);
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.2);
    let n = changes(&d);
    d.w.press('s');
    d.w.run(0.2);
    assert!(d.app().list().unwrap().threads.iter().all(|t| t.starred()));
    d.calm();
    assert_eq!((d.with("STARRED"), changes(&d) - n), (50, 1));
    // (each on the newest message that was sent or received, not on a draft)
    assert_eq!(d.g.now().mail.iter().filter(|m| m.has("STARRED")).count(), 50);
    assert!(!d.g.now().drafts.values().any(|m| m.has("STARRED")));
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.2);
    d.w.press('s');
    d.calm();
    assert_eq!((d.with("STARRED"), d.everything() == was), (0, true));

    d.go(Folder::Label(DRAFT.into()));
    d.calm();
    assert_eq!(d.rows().len(), 8);
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.3);
    let n = changes(&d);
    d.w.tap("Discard drafts");
    d.w.run(0.3);
    assert_eq!((d.w.toast().as_str(), d.rows().len()), ("8 drafts discarded", 0));
    assert!(d.w.until(40.0, |a| a.on_way.is_empty()));
    let binned = |d: &Desk| d.g.now().drafts.values().filter(|m| m.has("TRASH")).count();
    // (the conversations they're in stay as they are)
    assert_eq!((binned(&d), d.everything() == was, changes(&d) - n), (8, true, 1));
    d.w.tap("Undo");
    d.w.run(0.3);
    assert_eq!(d.rows().len(), 8);
    d.calm();
    assert_eq!((binned(&d), d.everything() == was, d.rows().len()), (0, true, 8));
}

/// From All Mail: what's in the inbox and what isn't gets back to where it was.
#[test]
fn all_that_match_elsewhere() {
    let mut d = desk(
        "all_mail",
        |s| {
            talks(s, 70);
            s.labels.push(serde_json::json!({ "id": "Label_1", "name": "Work", "type": "user" }));
            // some have it, one has it on one message only
            for k in [3, 60, 100] {
                let t = s.mail[2 * k].id.clone();
                s.relabel(&t, &["Label_1"], &[]);
            }
            let star = s.mail[2 * 110].id.clone();
            s.relabel(&star, &["STARRED"], &[]);
        },
        |_| {},
    );
    let was = d.everything();
    let all = |d: &mut Desk| {
        d.select_all("Select all 120 conversations in All Mail");
        assert_eq!(d.app().targets().len(), 120);
    };
    let ok = |d: &mut Desk| {
        d.w.run(0.3);
        assert!(matches!(d.app().popup, Some(Popup::Confirm { .. })));
        d.w.key("Enter");
        d.w.run(0.3);
        // (made, but the list may still be on its way)
        assert!(d.w.until(40.0, |a| a.on_way.is_empty()));
    };
    let back = |d: &mut Desk| {
        d.w.press('z');
        d.calm();
        assert_eq!(d.everything(), was, "all as it was");
    };
    // archived: the ones that weren't in the inbox don't get there with "Undo"
    all(&mut d);
    d.w.press('e');
    ok(&mut d);
    assert_eq!(d.with("INBOX"), 0);
    back(&mut d);
    // deleted
    all(&mut d);
    d.sign("#");
    ok(&mut d);
    assert_eq!((d.with("TRASH"), d.with("INBOX"), d.rows().len()), (120, 0, 0));
    assert_eq!(d.w.said(), "120 conversations moved to Trash.");
    back(&mut d);
    assert_eq!(d.rows().len(), 50);
    // spam
    all(&mut d);
    d.sign("!");
    ok(&mut d);
    assert_eq!((d.with("SPAM"), d.with("INBOX")), (120, 0));
    assert_eq!(d.w.said(), "120 conversations marked as spam.");
    back(&mut d);
    // a label, from its menu
    all(&mut d);
    d.w.press('l');
    d.w.run(0.4);
    d.w.write("work");
    d.w.key("Enter");
    d.w.run(0.2);
    if d.w.sees("Apply") {
        d.w.tap("Apply");
    }
    ok(&mut d);
    assert_eq!(d.g.now().mail.iter().filter(|m| m.has("Label_1")).count(), 240);
    back(&mut d);
    // one star is enough for a conversation, and it has one already
    all(&mut d);
    d.w.press('s');
    ok(&mut d);
    assert_eq!((d.with("STARRED"), d.g.now().mail.iter().filter(|m| m.has("STARRED")).count()), (120, 120));
    all(&mut d);
    d.w.press('s');
    ok(&mut d);
    assert_eq!(d.with("STARRED"), 0);
    // read
    all(&mut d);
    d.w.key("shift+I");
    ok(&mut d);
    assert_eq!(d.with("UNREAD"), 0);
}

/// Another selection, or another place: "all" is over.
#[test]
fn no_longer_all() {
    let mut d = desk("no_longer", |s| talks(s, 120), |_| {});
    d.go(Folder::Inbox);
    d.select_all("Select all 120 conversations in Inbox");
    // one of them unchecked: the rest of this page is meant
    let row = d.w.at("Talk 3");
    d.w.click(pos2(280.0, row.y));
    d.w.run(0.2);
    assert_eq!((d.app().all_matching, d.app().targets().len(), d.app().selected.len()), (false, 49, 49));
    let row = d.w.at("Talk 3");
    d.w.click(pos2(280.0, row.y));
    d.w.run(0.2);
    d.w.until_seen(5.0, "All 50 conversations on this page are selected.");
    // the menu beside the box
    d.select_all_again("Select all 120 conversations in Inbox");
    d.w.click(pos2(303.0, 90.0));
    d.w.run(0.3);
    d.w.tap("Unread");
    d.w.run(0.3);
    assert_eq!((d.app().all_matching, d.app().selected.len()), (false, 50));
    // another page
    d.select_all_again("Select all 120 conversations in Inbox");
    d.w.click(pos2(1356.0, 90.0));
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().all_matching, d.app().selected.len(), d.rows()[0].as_str()), (false, 0, "Talk 50"));
    // they're still being looked for, and one goes somewhere else
    d.g.now().lag = std::time::Duration::from_millis(400);
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.2);
    d.w.tap("Select all 120 conversations in Inbox");
    d.w.run(0.1);
    assert!(d.app().selecting);
    d.w.shot("selecting");
    d.w.tap("Starred");
    d.g.now().lag = Default::default();
    d.calm();
    d.w.run(3.0);
    assert_eq!((d.app().selecting, d.app().all_matching, d.app().selected.len()), (false, false, 0));
    // new mail comes in while all are selected: they stay it
    d.go(Folder::Inbox);
    d.select_all("Select all 120 conversations in Inbox");
    d.g.now().mail_from("Noa <noa@x.com>", "Fresh", "just now", None, &["INBOX", "UNREAD"], 0);
    assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].subject == "Fresh")));
    d.calm();
    assert_eq!((d.app().all_matching, d.app().targets().len()), (true, 120));
    assert!(!d.app().selected.contains(&d.row("Fresh").unwrap().id));
    // the drafts of several pages
    {
        let mut g = d.g.now();
        for k in 0..60 {
            g.draft(&format!("To: a@x.com\r\nSubject: Draft {k}\r\n\r\ntext"), "");
        }
        let t = g.mail[0].thread.clone();
        g.draft("To: a@x.com\r\nSubject: Re: Talk 0\r\n\r\nan answer", &t);
    }
    d.w.run(6.0);
    d.calm();
    d.go(Folder::Label(DRAFT.into()));
    assert_eq!(d.rows().len(), 50);
    d.select_all("Select all 61 conversations in Drafts");
    d.w.tap("Discard drafts");
    d.w.run(0.4);
    d.w.tap("OK");
    d.w.run(0.2);
    assert_eq!(d.w.toast(), "61 drafts discarded");
    // (on a slow connection this takes longer than "Undo" is there; under the mouse it stays)
    let toast = d.w.at("61 drafts discarded");
    d.w.hover(toast);
    d.calm();
    let trashed = |d: &Desk| d.g.now().drafts.values().filter(|m| m.has("TRASH")).count();
    assert_eq!((trashed(&d), d.with("TRASH"), d.rows().len()), (61, 0, 0), "the mail one of them answers stays");
    d.w.press('z');
    d.calm();
    assert_eq!((trashed(&d), d.rows().len()), (0, 50));
}

impl Desk {
    /// The same when they're checked already.
    fn select_all_again(&mut self, link: &str) {
        if !self.app().page_selected() {
            self.w.click(pos2(280.0, 90.0));
            self.w.run(0.2);
        }
        if !self.app().page_selected() {
            self.w.click(pos2(280.0, 90.0));
            self.w.run(0.2);
        }
        self.w.tap(link);
        assert!(self.w.until(20.0, |a| a.all_matching));
        self.w.run(0.3);
    }
}

#[test]
fn everything_read_and_back() {
    let mut d = desk("all_read", |s| talks(s, 70), |_| {});
    d.go(Folder::Inbox);
    let was = d.everything();
    let units = d.units(|d| {
        d.w.click(pos2(382.0, 90.0));
        d.w.run(0.3);
        d.w.tap("Mark all as read");
        d.w.until_seen(10.0, "70 conversations marked as read.");
        d.calm();
    });
    println!("{units} units");
    assert_eq!(d.with("UNREAD"), 50, "the ones that aren't in the inbox stay unread");
    assert!(d.app().list().unwrap().threads.iter().all(|t| !t.unread()));
    d.w.tap("Undo");
    d.calm();
    assert_eq!(d.everything(), was);
    assert!(d.app().list().unwrap().threads.iter().all(|t| t.unread()));
    // nothing to do
    d.go(Folder::Label(SENT.into()));
    d.w.click(pos2(382.0, 90.0));
    d.w.run(0.3);
    d.w.tap("Mark all as read");
    d.w.until_seen(10.0, "Everything is read already.");
    d.calm();
}

/// 120 conversations, 50 on a page.
#[test]
fn pages() {
    let mut d = desk("pages", |s| mails(s, 120), |_| {});
    d.go(Folder::Inbox);
    d.w.until_seen(5.0, "1–50 of 120");
    // (there's nothing newer: that does nothing)
    d.w.click(pos2(1312.0, 90.0));
    d.w.run(0.2);
    assert_eq!(d.rows()[0], "Subject 0");
    d.w.click(pos2(1356.0, 90.0));
    d.w.run(0.2);
    d.calm();
    d.w.until_seen(5.0, "51–100 of 120");
    assert_eq!((d.rows().len(), d.rows()[0].as_str()), (50, "Subject 50"));
    d.w.click(pos2(1356.0, 90.0));
    d.w.run(0.2);
    d.calm();
    d.w.until_seen(5.0, "101–120 of 120");
    assert_eq!((d.rows().len(), d.rows()[0].as_str()), (20, "Subject 100"));
    // (that's the last one)
    d.w.click(pos2(1356.0, 90.0));
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.rows()[0], "Subject 100");
    // read one here, and back to this very page
    d.open("Subject 103");
    d.w.until_seen(5.0, "104 of 120");
    d.w.press('u');
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.app().open.is_none(), d.rows()[0].as_str()), (true, "Subject 100"));
    d.w.until_seen(5.0, "101–120 of 120");
    // on with the keyboard: g then p is the page before
    d.w.press('g');
    d.w.press('p');
    d.w.run(0.2);
    d.calm();
    d.w.until_seen(5.0, "51–100 of 120");
    // one archived on this page: the next one moves up
    let n = d.rows().len();
    d.w.right_click(d.w.at("Subject 60"));
    d.w.run(0.3);
    d.w.tap("Archive");
    d.w.run(0.3);
    d.calm();
    d.w.run(4.0);
    d.calm();
    assert_eq!((d.rows().len(), d.rows().contains(&"Subject 60".to_string()), d.rows().contains(&"Subject 100".to_string())), (n, false, true));
    d.w.until_seen(5.0, "51–100 of 119");
    // new mail comes while an older page is on screen: that page stays the one it is
    d.g.now().mail_from("Noa <noa@x.com>", "Fresh", "just now", None, &["INBOX", "UNREAD"], 0);
    d.w.run(8.0);
    d.calm();
    d.w.until_seen(5.0, "51–100 of 120");
    assert_eq!(d.rows()[0], "Subject 49");
    // a click on "Inbox" is the way to its first page
    d.w.tap("Inbox");
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.rows()[0], "Fresh");
    d.w.until_seen(5.0, "1–50 of 120");
}

/// What it costs to read, and what's marked as read by it.
#[test]
fn reading() {
    let mut d = desk(
        "reading",
        |s| {
            mails(s, 8);
            let m = s.mail_from("Ron <ron@x.com>", "Talk", "one", None, &["INBOX", "UNREAD"], 30);
            for k in 0..5 {
                s.mail_from("Noa <noa@x.com>", "Re: Talk", &format!("answer {k}"), Some(&m.thread), &["INBOX", "UNREAD"], 20 - k);
            }
        },
        |_| {},
    );
    let first = d.units(|d| {
        d.open("Subject 1");
        d.w.until_seen(5.0, "Text of mail 1.");
    });
    assert!(first < 150.0, "{first} units for a conversation with one mail");
    d.w.press('u');
    d.w.run(0.3);
    let again = d.units(|d| {
        d.w.tap("Subject 1");
        d.w.run(0.2);
        d.w.until_seen(5.0, "Text of mail 1.");
    });
    assert!(again < 6.0, "{again} units to look at it once more");
    // a longer one: every message of it is read then, also in the list, and it says so at once
    d.w.press('u');
    d.w.run(0.3);
    assert!(d.row("Talk").unwrap().unread());
    let long = d.units(|d| {
        d.w.tap("Talk");
        d.w.run(0.1);
        assert!(!d.row("Talk").unwrap().unread(), "read at once in the list");
        assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
        d.calm();
    });
    assert!(long < 160.0, "{long} units");
    assert_eq!(d.labels("Talk"), ["INBOX"; 6].join("|"));
    d.w.shot("talk");
    // j and k: the older and the newer one, without the list in between
    d.w.press('u');
    d.w.run(0.3);
    d.open("Subject 3");
    d.w.press('j');
    d.w.run(0.2);
    d.w.until_seen(5.0, "Text of mail 4.");
    d.w.press('k');
    d.w.run(0.2);
    d.w.until_seen(5.0, "Text of mail 3.");
    d.w.press('k');
    d.w.run(0.2);
    d.w.until_seen(5.0, "Text of mail 2.");
    d.calm();
    // "Mark as unread": back to the list, where it's bold again
    d.w.key("shift+U");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().open.is_none() && d.row("Subject 2").unwrap().unread());
    assert_eq!(d.labels("Subject 2"), "INBOX,UNREAD");
    // unread from one message on
    d.open("Talk");
    d.w.tap("answer 3");
    d.w.run(0.4);
    d.message_menu("answer 3", "Mark unread from here");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().open.is_none());
    assert_eq!(d.labels("Talk"), "INBOX|INBOX|INBOX|INBOX|INBOX,UNREAD|INBOX,UNREAD");
}

/// Somebody answers while their conversation is open.
#[test]
fn an_answer_comes_while_reading() {
    let mut d = desk(
        "while_reading",
        |s| {
            mails(s, 4);
            s.mail_from("Ron <ron@x.com>", "Talk", "one", None, &["INBOX"], 30);
        },
        |_| {},
    );
    d.open("Talk");
    let t = d.app().open.clone().unwrap();
    let cost = d.units(|d| {
        d.g.now().mail_from("Noa <noa@x.com>", "Re: Talk", "and the answer", Some(&t), &["INBOX", "UNREAD"], 0);
        d.w.until_seen(10.0, "and the answer");
        d.calm();
    });
    assert!(cost < 200.0, "{cost}");
    d.w.run(3.0);
    d.calm();
    d.w.shot("answer-came");
    assert_eq!(d.labels("Talk"), "INBOX|INBOX", "it's on screen: that's read");
    assert!(!d.row("Talk").unwrap().unread());
    // one being written to the first message stays as it is
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("My words");
    d.g.now().mail_from("Lior <lior@x.com>", "Re: Talk", "a third one", Some(&t), &["INBOX", "UNREAD"], 0);
    d.w.until_seen(10.0, "a third one");
    d.w.write(" go on");
    assert_eq!(d.app().composes[0].own_text().trim(), "My words go on");
    d.calm();
    d.w.shot("answer-came-writing");
    // one that's out of sight isn't read yet, and there's a way to it
    let long = (0..80).map(|k| format!("line {k}\r\n")).collect::<String>();
    d.g.now().mail_from("Lior <lior@x.com>", "Re: Talk", &long, Some(&t), &["INBOX", "UNREAD"], 0);
    d.w.until_seen(10.0, "line 0");
    d.w.shot("answer-came-long");
    d.calm();
    assert!(!d.labels("Talk").contains("UNREAD"));
    d.g.now().mail_from("Noa <noa@x.com>", "Re: Talk", "far down", Some(&t), &["INBOX", "UNREAD"], 0);
    d.w.until_seen(10.0, "1 new message");
    d.w.run(1.0);
    d.calm();
    d.w.shot("new-message");
    assert!(!d.w.sees("far down") && d.labels("Talk").ends_with("INBOX,UNREAD"), "{}", d.labels("Talk"));
    d.w.tap("1 new message");
    d.w.run(1.0);
    d.calm();
    assert!(d.w.sees("far down") && !d.w.sees("1 new message") && !d.labels("Talk").contains("UNREAD"), "{}", d.labels("Talk"));
}

/// The list didn't know yet of an answer that's there when the conversation opens.
#[test]
fn read_with_what_came_since() {
    let mut d = desk(
        "since",
        |s| {
            mails(s, 4);
            s.mail_from("Ron <ron@x.com>", "Talk", "one", None, &["INBOX"], 30);
        },
        |_| {},
    );
    d.w.run(5.2);
    d.calm();
    let t = d.row("Talk").unwrap().id;
    d.g.now().mail_from("Noa <noa@x.com>", "Re: Talk", "just now", Some(&t), &["INBOX", "UNREAD"], 0);
    assert!(!d.row("Talk").unwrap().unread());
    d.open("Talk");
    d.w.until_seen(5.0, "just now");
    d.w.run(6.0);
    d.calm();
    assert_eq!(d.labels("Talk"), "INBOX|INBOX");
    assert!(!d.row("Talk").unwrap().unread());
}

/// A blocked sender's new mail isn't seen anywhere but in Spam.
#[test]
fn blocked() {
    let mut d = desk("blocked", |s| mails(s, 4), |_| {});
    d.open("Subject 1");
    d.message_menu("Text of mail 1.", "Block \"Person 1\"");
    d.w.run(0.3);
    d.w.shot("block");
    d.w.tap("Block");
    d.w.run(0.3);
    d.calm();
    d.w.press('u');
    d.w.run(0.3);
    // (the helper would do the same; the window doesn't wait for it)
    d.g.now().mail_from("Person 1 <P1@x.com>", "Buy this", "now", None, &["INBOX", "UNREAD"], 0);
    for _ in 0..40 {
        d.w.run(0.25);
        assert!(!d.w.sees("Buy this"));
    }
    d.calm();
    assert_eq!(d.labels("Buy this"), "SPAM,UNREAD");
    assert_eq!(d.labels("Subject 1"), "INBOX", "what was there before stays");
    d.go(Folder::Label(SPAM.into()));
    assert_eq!(d.rows(), ["Buy this"]);
    // and back
    d.go(Folder::All);
    d.open("Subject 1");
    d.message_menu("Text of mail 1.", "Unblock \"Person 1\"");
    d.w.run(0.3);
    d.calm();
    d.w.press('u');
    d.g.now().mail_from("Person 1 <p1@x.com>", "Sorry", "again", None, &["INBOX", "UNREAD"], 0);
    d.w.until_seen(10.0, "Sorry");
    d.calm();
    assert_eq!(d.labels("Sorry"), "INBOX,UNREAD");
}

/// Muted: new mail in it doesn't come to the inbox.
#[test]
fn muted() {
    let mut d = desk("muted", |s| mails(s, 6), |_| {});
    d.go(Folder::Inbox);
    let id = d.row("Subject 2").unwrap().id;
    d.w.app.cursor = Some(2);
    d.w.press('m');
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.labels("Subject 2").as_str(), d.row("Subject 2").is_none()), ("", true));
    assert!(d.w.said().starts_with("Conversation muted."), "{}", d.w.said());
    d.w.shot("muted");
    d.w.press('z');
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.labels("Subject 2").as_str(), d.app().muted(&id)), ("INBOX", false));
    d.w.app.cursor = Some(2);
    d.w.press('m');
    d.w.run(0.3);
    d.calm();
    // muted together with another one, and that taken back: this one was muted before
    d.go(Folder::All);
    for s in ["Subject 2", "Subject 4"] {
        let y = d.w.at(s).y;
        d.w.click(pos2(280.0, y));
    }
    d.w.press('m');
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "2 conversations muted.");
    d.w.press('z');
    d.w.run(0.3);
    d.calm();
    let other = d.row("Subject 4").unwrap().id;
    assert_eq!((d.app().muted(&id), d.app().muted(&other), d.labels("Subject 2").as_str(), d.labels("Subject 4").as_str()), (true, false, "", "INBOX"));
    d.go(Folder::Inbox);
    d.g.now().mail_from("Person 2 <p2@x.com>", "Re: Subject 2", "are you there?", Some(&id), &["INBOX", "UNREAD"], 0);
    d.w.run(12.0);
    d.calm();
    println!("{}", d.labels("Subject 2"));
    assert!(!d.labels("Subject 2").contains("INBOX"), "{}", d.labels("Subject 2"));
    assert!(d.row("Subject 2").is_none());
    // in All Mail it says so, and it can be heard again
    d.go(Folder::All);
    d.w.shot("muted-all-mail");
    d.open("Subject 2");
    d.w.until_seen(5.0, "This conversation is muted. New messages in it skip your inbox.");
    d.w.tap("Unmute");
    d.w.run(0.3);
    assert!(!d.app().muted(&id));
    d.g.now().mail_from("Person 2 <p2@x.com>", "Re: Subject 2", "hello again", Some(&id), &["INBOX", "UNREAD"], 0);
    d.w.run(12.0);
    d.calm();
    assert!(d.labels("Subject 2").contains("INBOX"));
}

/// What doesn't fit a search any more stays in it until it's asked for again.
#[test]
fn a_search_for_unread_mail() {
    let mut d = desk("unread", |s| mails(s, 9), |_| {});
    d.w.press('/');
    d.w.write("is:unread\n");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Subject 0", "Subject 3", "Subject 6"]);
    d.open("Subject 3");
    d.w.press('u');
    d.w.run(0.3);
    d.calm();
    d.w.run(8.0);
    d.calm();
    assert_eq!(d.rows(), ["Subject 0", "Subject 3", "Subject 6"], "it doesn't vanish because it was read");
    assert!(!d.row("Subject 3").unwrap().unread());
    // new mail comes into it all the same
    d.g.now().mail_from("Noa <noa@x.com>", "Fresh", "just now", None, &["INBOX", "UNREAD"], 0);
    assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].subject == "Fresh")));
    d.calm();
    assert_eq!(d.rows(), ["Fresh", "Subject 0", "Subject 3", "Subject 6"]);
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Fresh", "Subject 0", "Subject 6"], "refreshed");
}

/// Quicker than Gmail answers: what's on screen is what was asked for last.
#[test]
fn going_on_before_it_is_there() {
    let mut d = desk(
        "quick",
        |s| {
            mails(s, 6);
            for k in 0..3 {
                s.mail_from("Dana Levi <dana.quick@gmail.com>", &format!("Sent {k}"), "x", None, &["SENT"], k);
                s.mail_from("Spammer <s@x.com>", &format!("Spam {k}"), "x", None, &["SPAM"], k);
            }
            s.mail_from("Ron <ron@x.com>", "Star", "x", None, &["INBOX", "STARRED"], 100);
        },
        |_| {},
    );
    d.g.now().lag = std::time::Duration::from_millis(250);
    d.w.tap("Sent");
    d.w.run(0.2);
    d.w.tap("Starred");
    d.w.run(0.2);
    d.w.tap("Inbox");
    d.w.run(0.2);
    d.w.tap("Sent");
    d.w.run(0.2);
    d.w.tap("Starred");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.rows(), d.app().folder.clone()), (vec!["Star".to_string()], Folder::Label(STARRED.into())));
    // two conversations, the second one before the first one is there
    d.go(Folder::Inbox);
    d.w.tap("Subject 1");
    d.w.run(0.1);
    d.w.press('j');
    d.w.run(0.1);
    d.w.press('j');
    d.w.run(0.1);
    assert!(d.w.until(20.0, |a| a.shown_now().is_some_and(|t| t.subject == "Subject 3")));
    d.w.until_seen(5.0, "Text of mail 3.");
    d.calm();
    d.w.until_seen(1.0, "Text of mail 3.");
    // and back to the list before the conversation is there: it doesn't open any more
    d.w.press('u');
    d.w.run(0.2);
    d.w.tap("Subject 5");
    d.w.run(0.1);
    d.w.press('u');
    d.w.run(0.1);
    d.calm();
    d.w.run(1.0);
    assert!(d.app().open.is_none());
}
