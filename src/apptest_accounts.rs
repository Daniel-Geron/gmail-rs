//! Several accounts against the stand-in (see apptest.rs), one mailbox each: the combined inbox,
//! switching, writing from another address, and an account that's signed out.

use crate::app::{Act, Popup};
use crate::apptest::{Desk, mails, starting, two_accounts};
use crate::fake::{Fake, State};
use crate::mail::Folder;
use crate::model::*;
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
