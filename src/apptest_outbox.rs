//! More of the whole app against the stand-in (see apptest.rs): what can go wrong after "Send",
//! the Outbox, and closing the window with mail that isn't out yet.

use crate::app::{Act, App, Popup};
use crate::apptest::{Desk, SPEED, account, desk, mails, two_accounts};
use crate::backend::App as _;
use crate::drive::Win;
use crate::fake::Trouble::*;
use crate::mail::Folder;

impl Desk {
    /// The number next to a name at the left ("" if there's none).
    fn count(&self, name: &str) -> String {
        let all = self.w.seen();
        let y = all.iter().find(|t| t.0 == name && t.1.left() < 200.0).unwrap_or_else(|| panic!("no {name}: {:?}", self.w.texts())).1.center().y;
        all.iter().find(|t| t.1.left() > 150.0 && t.1.right() < 256.0 && (t.1.center().y - y).abs() < 8.0 && t.0.chars().all(|c| c.is_ascii_digit())).map_or(String::new(), |t| t.0.clone())
    }

    /// The window is closed, and opened again later.
    fn close_and_open(&mut self) {
        self.close();
        self.open_again();
    }

    fn close(&mut self) {
        self.w.app.on_exit();
    }

    /// The app is started again, with what it left on this PC.
    pub(crate) fn open_again(&mut self) {
        let (s, store) = (self.w.app.s.clone(), self.w.app.store.clone());
        let a = account(&self.g, &self.me);
        self.w = Win::new(SPEED, |ctx| App::with(ctx, s, None, vec![a], store));
        self.w.run(0.4);
    }

    fn waits(&mut self, n: usize) {
        assert!(self.w.until(30.0, |a| a.sends.iter().filter(|s| s.waits()).count() == n), "{} wait, {:?}", self.app().sends.len(), self.w.toast());
        self.w.run(0.3);
    }

    fn send(&mut self, subject: &str, text: &str) {
        self.write_to("ron@x.com", subject);
        self.w.write(text);
        self.w.key("ctrl+Enter");
    }
}

/// A message that was sent isn't a draft any more, though Gmail keeps it as one until the time
/// for "Undo" is over.
#[test]
fn drafts_while_sending() {
    let mut d = desk("draftcount", |s| {
        mails(s, 3);
        let me = s.me.clone();
        s.draft(&format!("From: {me}\r\nTo: x@x.com\r\nSubject: Old one\r\n\r\nstill to do"), "");
    }, |s| s.undo_send = 10);
    d.w.run(0.5);
    assert_eq!(d.count("Drafts"), "1");
    // written for a while: it's one more
    d.write_to("ron@x.com", "Count me");
    d.w.write("some text");
    assert!(d.w.until(20.0, |a| a.composes[0].saved_note == "Draft saved"));
    assert!(d.w.until(20.0, |a| a.accts[0].label("DRAFT").is_some_and(|l| l.messages_total == 2)));
    d.calm();
    assert_eq!(d.count("Drafts"), "2");
    // sent: at once one less, and it stays that way all the time
    d.w.key("ctrl+Enter");
    for _ in 0..14 {
        d.w.run(1.0);
        assert_eq!(d.count("Drafts"), "1");
        assert!(d.sent().is_empty(), "the time for Undo isn't over yet");
    }
    // taken back: it's one again
    d.w.tap("Undo");
    d.w.run(0.5);
    assert_eq!(d.count("Drafts"), "2");
    d.w.key("ctrl+shift+D");
    d.w.run(0.3);
    assert_eq!(d.count("Drafts"), "1");
    d.calm();
    d.w.run(8.0);
    assert_eq!((d.count("Drafts"), d.drafts().len()), ("1".to_string(), 1));
    // one that's sent before it was ever saved
    d.send("Quick", "one");
    let mut seen = std::collections::BTreeSet::new();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while d.sent().is_empty() && std::time::Instant::now() < end {
        d.w.run(0.4);
        seen.insert(d.count("Drafts"));
    }
    d.gone();
    d.w.run(8.0);
    d.calm();
    seen.insert(d.count("Drafts"));
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["1"], "it never looks like a draft");
}

/// Gmail refuses a message: it's open again, says why, and can be sent when that's put right.
#[test]
fn refused_and_why() {
    let mut d = desk("why", |s| mails(s, 3), |s| s.undo_send = 0);
    for (n, (code, answer, says, to_box)) in [
        (400u16, "Invalid Cc header", "Gmail doesn't accept an address in the \"Cc\" field.", true),
        (400, "Recipient address required", "Please specify at least one recipient.", true),
        (413, "Request Entity Too Large", "The message is too big. Gmail takes 25 MB at most", false),
        (403, "Daily user sending limit exceeded", "Gmail has a limit on how much an account can send", false),
        (400, "Mail service not enabled", "Gmail's answer was: 400 Mail service not enabled", false),
    ].into_iter().enumerate() {
        d.g.trouble("drafts/send", &[Status(code, answer)]);
        d.send(&format!("Try {n}"), "the text");
        assert!(d.w.until(20.0, |a| a.popup.is_some()), "{answer}: {:?}", d.w.toast());
        d.w.run(0.5);
        assert!(d.w.sees("Your message wasn't sent") && d.w.sees(says) && d.w.sees("The message is open again, so nothing is lost."), "{answer}: {:?}", d.w.texts());
        if n == 2 {
            d.w.shot("too-big");
        }
        d.w.key("Enter");
        d.w.run(1.2);
        assert_eq!((d.app().popup.is_none(), d.compose().body.as_str(), d.sent().len()), (true, "the text", n));
        // the keyboard is where it has to be put right
        d.w.write("!");
        assert_eq!((d.compose().body.contains('!'), d.compose().to.typing.as_str()), (!to_box, if to_box { "!" } else { "" }), "{answer}");
        if to_box {
            d.w.key("Backspace");
        }
        d.w.key("ctrl+Enter");
        d.gone();
        assert_eq!((d.sent().len(), d.drafts().len()), (n + 1, 0));
    }

    // trouble of Gmail's own goes by: it's tried again by itself, and nobody has to do anything
    let trouble: Vec<_> = (0..2000).map(|k| if k % 3 == 1 { Status(500, "Internal error encountered.") } else { Status(503, "The service is currently unavailable.") }).collect();
    d.g.trouble("drafts/send", &trouble);
    d.send("Bad day", "x");
    d.waits(1);
    assert_eq!(d.w.toast(), "Gmail isn't taking the message right now. It's tried again by itself until it's sent.");
    d.w.tap("Outbox");
    d.w.run(0.5);
    // (in tests the pauses between the tries are short)
    d.w.until_seen(10.0, "Gmail has trouble at the moment.");
    d.w.shot("outbox-trouble");
    d.w.tap("Close");
    d.w.run(1.2);
    assert!(d.app().popup.is_none() && d.sent().len() == 5);
    d.g.now().trouble.clear();
    assert!(d.w.until(40.0, |a| a.sends.iter().all(|s| !s.waits())));
    d.gone();
    assert_eq!((d.sent().len(), d.w.said()), (6, "Message sent"));
    // the limit for a day's mail: that one waits, too
    d.g.trouble("drafts/send", &[Status(429, "User-rate limit exceeded.  Retry after 2099-01-01T00:00:00.000Z (Mail sending)")]);
    let was = d.g.asked("drafts/send");
    d.send("One too many", "x");
    d.waits(1);
    assert_eq!(d.g.asked("drafts/send"), was + 1, "it isn't asked again and again");
    d.w.tap("Outbox");
    d.w.run(0.5);
    assert!(d.w.sees("Gmail has a limit on how much an account can send, and this one has reached it. Please try again later. Next try in 60 min."), "{:?}", d.w.texts());
    d.w.shot("outbox-limit");
    d.w.tap("Try now");
    d.gone();
    assert_eq!((d.sent().len(), d.drafts().len()), (7, 0));
}

/// "Undo" is what's clicked in the first second after "Send": it's there at once, stays in its
/// place when "Sending…" becomes "Message sent", and works all the time.
#[test]
fn undo_stays_where_it_is() {
    let mut d = desk("still", |s| mails(s, 3), |s| s.undo_send = 8);
    d.write_to("ron@x.com", "Hold on");
    d.w.write("the text");
    // (saving it takes a while)
    d.g.trouble("drafts", &[Late(700)]);
    d.w.key("ctrl+Enter");
    d.w.run(0.6);
    d.w.shot("sending");
    let (undo, begin) = (d.w.at("Undo"), d.w.find("Sending…").unwrap().left());
    assert!(!d.w.sees("View message"));
    let mut said = vec![d.w.toast()];
    while !d.w.sees("View message") {
        d.w.frame(vec![]);
        assert!((d.w.at("Undo") - undo).length() < 0.6, "{:?} {undo:?}, {}", d.w.at("Undo"), d.w.toast());
        said.push(d.w.toast());
    }
    said.dedup();
    assert_eq!(said, ["Sending…", "Message sent"]);
    assert!((d.w.find("Message sent").unwrap().left() - begin).abs() < 0.6);
    d.w.shot("message-sent");
    // aimed at while it was being sent, clicked when it was
    d.w.click(undo);
    d.w.run(0.8);
    assert_eq!((d.compose().subject.as_str(), d.app().sends.len(), d.app().open.clone()), ("Hold on", 0, None));
    d.calm();
    assert!(d.sent().is_empty() && d.drafts().len() == 1);
    // and while it's still on its way
    d.g.trouble("drafts", &[Late(1500)]);
    d.w.tap("Send");
    d.w.run(0.2);
    d.w.tap("Undo");
    d.w.run(0.8);
    assert_eq!((d.app().composes.len(), d.app().sends.len()), (1, 0));
    d.calm();
    d.w.run(3.0);
    assert!(d.sent().is_empty());
    // the last time it's meant
    d.w.tap("Send");
    assert!(d.w.until(30.0, |a| a.sends.iter().all(|s| matches!(s.at, crate::sending::State::Sent(..)))));
    assert_eq!(d.w.toast(), "Message sent");
    d.w.frame(vec![]);
    assert!(d.w.sees("View message") && !d.w.sees("Undo"));
    d.calm();
    assert_eq!((d.sent().len(), d.drafts().len()), (1, 0));
}

/// Nobody's told that a message is sent before it is, however often it's tried; and the same
/// trouble isn't told again at every try.
#[test]
fn only_said_when_it_is_so() {
    let mut d = desk("honest", |s| mails(s, 3), |s| s.undo_send = 0);
    d.g.trouble("drafts/send", &vec![Status(503, "The service is currently unavailable."); 2000]);
    d.send("Wait for it", "x");
    d.waits(1);
    let tries = |d: &Desk| d.g.asked("drafts/send");
    let was = tries(&d);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while tries(&d) < was + 3 && std::time::Instant::now() < end {
        d.w.frame(vec![]);
        assert!(!d.w.sees("Message sent"), "{}", d.w.toast());
    }
    assert!(tries(&d) >= was + 3);
    // closed with its ×, it's quiet
    if d.w.toast().starts_with("Gmail isn't taking") {
        let p = d.w.at("Outbox") + egui::vec2(44.0, 0.0);
        d.w.click(p);
        d.w.run(1.2);
    }
    assert_eq!((d.w.toast().as_str(), d.w.said()), ("", "Gmail isn't taking the message right now. It's tried again by itself until it's sent."));
    let was = tries(&d);
    while tries(&d) < was + 2 {
        d.w.frame(vec![]);
        assert_eq!(d.w.toast(), "");
    }
    d.g.now().trouble.clear();
    d.w.until_seen(60.0, "Message sent");
    assert_eq!(d.sent().len(), 1);
}

/// Several messages without a connection: each has its line in the Outbox.
#[test]
fn several_in_the_outbox() {
    let mut d = desk("severalout", |s| {
        mails(s, 3);
        s.mail_from("Ron <ron@x.com>", "Talk", "How are you?", None, &["INBOX"], 30);
    }, |s| s.undo_send = 0);
    d.open("Talk");
    d.g.now().offline = true;
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Fine, thanks");
    d.w.key("ctrl+Enter");
    d.waits(1);
    // it's in its conversation, and says that it hasn't gone yet
    assert!(d.w.sees("Not sent yet. There's no connection to Gmail. It's sent as soon as that's over."), "{:?}", d.w.texts());
    d.w.shot("waits-in-talk");
    d.w.press('u');
    d.w.run(0.5);
    d.send("Second", "two");
    d.waits(2);
    d.send("Third one with a long subject that goes on and on until there's no more room for it in the Outbox", "three");
    d.waits(3);
    assert_eq!(d.count("Outbox"), "3");
    let p = d.w.at("Outbox");
    d.w.click(p);
    d.w.run(0.6);
    d.w.shot("outbox-three");
    assert!(d.w.sees("Second") && d.w.sees("There's no connection to Gmail. Next try in ") && d.w.sees("Re: Talk"), "{:?}", d.w.texts());
    // "Edit": open again, and it doesn't go by itself any more
    let y = d.w.at("Second").y;
    let edit = d.w.seen().into_iter().filter(|t| t.0 == "Edit").map(|t| t.1.center()).min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs())).unwrap();
    d.w.click(edit);
    d.w.run(1.2);
    assert_eq!((d.app().popup.is_none(), d.compose().subject.as_str(), d.app().sends.len()), (true, "Second", 2));
    assert_eq!(d.count("Outbox"), "2");
    // one of them right now, the other by itself
    d.g.now().offline = false;
    d.w.app.popup = Some(Popup::Outbox);
    d.w.run(0.6);
    if d.w.sees("Try now") {
        d.w.tap("Try now");
    }
    d.w.run(0.3);
    assert!(d.w.until(60.0, |a| a.sends.iter().all(|s| matches!(s.at, crate::sending::State::Sent(..)))));
    d.w.run(0.5);
    assert!(d.w.sees("Everything is sent."), "{:?}", d.w.texts());
    d.w.shot("outbox-empty");
    d.w.key("Escape");
    d.w.run(1.2);
    let mut sent: Vec<String> = d.sent().iter().map(|m| m.subject.chars().take(5).collect()).collect();
    sent.sort();
    assert_eq!(sent, ["Re: T", "Third"]);
    assert!(!d.w.texts().iter().any(|t| t == "Outbox") && !d.w.sees("Not sent yet."), "{:?}", d.w.texts());
    d.w.app.acts.push(Act::Go(Folder::Label("SENT".into())));
    d.w.run(0.5);
    d.calm();
    assert_eq!(d.rows().len(), 2);
}

/// Signing out with mail that waits: it's said, and it goes when one is back.
#[test]
fn signed_out_with_unsent_mail() {
    let (mut d, g2) = two_accounts("waitout", |s| mails(s, 2), |s| mails(s, 2), |s| s.undo_send = 0);
    d.w.click(egui::pos2(1127.0, 32.0));
    d.w.run(0.5);
    d.calm();
    g2.now().offline = true;
    d.send("From work", "later");
    d.waits(1);
    d.write_to("noa@x.com", "Half done");
    d.w.write("not finished");
    let work = d.app().cur;
    d.w.app.acts.push(Act::SignOut(work));
    d.w.run(0.5);
    assert!(d.w.sees("There are 2 messages from this account that aren't sent yet. Everything stays on this PC and goes on when you sign in to this account again."), "{:?}", d.w.texts());
    d.w.shot("sign-out-unsent");
    d.w.tap("Sign out");
    d.w.run(0.5);
    d.calm();
    assert_eq!((d.app().accts.len(), d.app().me(), d.app().composes.len()), (1, d.me.clone(), 0));
    assert_eq!(d.count("Outbox"), "1");
    let p = d.w.at("Outbox");
    d.w.click(p);
    d.w.run(0.6);
    d.w.shot("outbox-signed-out");
    assert!(d.w.sees("work.waitout@gmail.com is signed out") && d.w.sees("Sign in"), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(1.2);
    // back again
    g2.now().offline = false;
    let info = crate::config::AccountInfo { email: "work.waitout@gmail.com".into(), name: "Dana at work".into(), ..Default::default() };
    d.w.app.signed_in(info, g2.api());
    assert!(d.w.until(40.0, |a| a.sends.iter().all(|s| matches!(s.at, crate::sending::State::Sent(..)))));
    d.w.run(1.0);
    assert_eq!(g2.now().sent().len(), 1);
    assert_eq!((d.compose().subject.as_str(), d.compose().body.as_str(), d.compose().from.email.as_str()), ("Half done", "not finished", "work.waitout@gmail.com"));
}

/// "Undo" a moment too late: it says so, and the message goes out once.
#[test]
fn too_late_to_undo() {
    let mut d = desk("toolate", |s| mails(s, 2), |s| s.undo_send = 1);
    d.g.trouble("drafts/send", &[Late(2500)]);
    d.send("Gone", "x");
    // (Gmail is sending it, and takes its time)
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while d.g.asked("drafts/send") == 0 && std::time::Instant::now() < end {
        d.w.run(0.1);
    }
    d.w.run(0.2);
    d.w.tap("Undo");
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "It's too late to undo: the message is already on its way.");
    d.gone();
    assert_eq!((d.sent().len(), d.app().composes.len()), (1, 0));
}

/// "Send" while a file is still being read, and whatever is closed then: the message goes out with
/// its file, or it's said that it didn't.
#[test]
fn closed_while_files_are_read() {
    let mut d = desk("midfile", |s| mails(s, 3), |s| s.undo_send = 20);
    let with_file = |d: &mut Desk, subject: &str, file: &str| {
        let f = d.file(file, &[7; 3000]);
        d.write_to("ron@x.com", subject);
        d.w.write("here it is");
        let id = d.compose().id;
        d.w.app.attach(id, vec![f.clone()], false);
        d.w.run(0.1);
        assert_eq!(d.compose().ui.loading, 1);
        f
    };
    // the app is closed right after "Send"
    with_file(&mut d, "With a file", "slowly.bin");
    d.w.key("ctrl+Enter");
    d.w.run(0.1);
    assert!(d.compose().ui.send_after, "it waits for the file");
    d.close();
    let files = |d: &Desk| d.sent().iter().map(|m| m.attachments.iter().map(|a| a.filename.clone()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>();
    assert_eq!((files(&d), d.drafts().len()), (vec!["slowly.bin".to_string()], 0));
    d.open_again();
    d.calm();
    assert_eq!((d.app().composes.len(), d.app().store.keys().len(), d.w.toast().as_str()), (0, 0, ""));

    // only the message is closed: the file gets into the draft
    with_file(&mut d, "To go on with", "slowly 2.bin");
    let id = d.compose().id;
    d.w.app.close_compose(id);
    d.w.run(0.1);
    assert_eq!(d.app().composes.len(), 1, "it's still being saved");
    assert!(d.w.until(20.0, |a| a.composes.is_empty()));
    d.calm();
    let has = |d: &Desk| d.g.now().drafts.values().map(|m| m.read()).map(|m| (m.subject.clone(), m.attachments.len())).collect::<Vec<_>>();
    assert_eq!(has(&d), [("To go on with".to_string(), 1)]);
    // ... also when it's all there is in it
    let f = d.file("slowly 3.bin", &[1; 500]);
    d.w.press('c');
    d.w.run(0.6);
    let id = d.compose().id;
    d.w.app.attach(id, vec![f], false);
    d.w.app.close_compose(id);
    assert!(d.w.until(20.0, |a| a.composes.is_empty()));
    d.calm();
    assert_eq!(has(&d).iter().filter(|x| x.1 == 1).count(), 2, "{:?}", has(&d));

    // the file is gone before it's read: that's no message without it
    let f = with_file(&mut d, "Without its file", "slowly 4.bin");
    d.w.key("ctrl+Enter");
    std::fs::remove_file(f).unwrap();
    d.close();
    let said = d.w.launched("Without its file");
    assert!(said.contains("Your message to ron@x.com wasn't sent") && said.contains("\"slowly 4.bin\"") && said.contains("open again when you start"), "{said}");
    assert_eq!(files(&d).len(), 1);
    d.open_again();
    assert_eq!((d.compose().subject.as_str(), d.compose().body.as_str()), ("Without its file", "here it is"));
    assert_eq!(d.w.toast(), "A message wasn't sent or saved last time. Here it is again.");
}

/// Gmail refuses a message when the window is closed already.
#[test]
fn refused_while_closing() {
    let mut d = desk("lastword", |s| mails(s, 3), |s| s.undo_send = 20);
    d.g.trouble("drafts/send", &[Status(400, "Not this one")]);
    d.g.trouble("messages/send", &[Status(400, "Not this one")]);
    d.send("Turned down", "text");
    d.w.run(0.3);
    d.close();
    assert!(d.sent().is_empty());
    let said = d.w.launched("Turned down");
    assert!(said.contains("Your message to ron@x.com wasn't sent") && said.contains("Not this one"), "{said}");
    d.open_again();
    assert_eq!((d.app().composes.len(), d.compose().subject.as_str()), (1, "Turned down"));
    // it can go now
    d.w.tap("Send");
    d.gone();
    assert_eq!((d.sent().len(), d.drafts().len()), (1, 0));
}

/// Changes that take more than one step are finished, too.
#[test]
fn closed_in_the_middle_of_changes() {
    let mut d = desk("middle", |s| mails(s, 6), |_| {});
    let slow = |d: &Desk| d.g.now().lag = std::time::Duration::from_millis(150);
    let ids: Vec<String> = ["Subject 1", "Subject 2"].iter().map(|s| d.row(s).unwrap().id).collect();
    // a new label for two conversations: it's made, then it's put on them
    slow(&d);
    d.w.app.acts.push(Act::NewLabel("Later".into(), ids));
    d.w.frame(vec![]);
    d.close();
    let label = d.g.now().labels.iter().find(|l| l["name"] == "Later").expect("the label")["id"].as_str().unwrap().to_string();
    assert_eq!((d.labels("Subject 1"), d.labels("Subject 2")), (format!("INBOX,{label}"), format!("INBOX,{label}")));
    d.g.now().lag = Default::default();
    d.open_again();
    d.calm();
    // everything read: what's unread is looked up first
    assert!(d.labels("Subject 3").contains("UNREAD"));
    slow(&d);
    d.w.app.acts.push(Act::MarkAllRead);
    d.w.frame(vec![]);
    d.close();
    assert_eq!((0..6).filter(|k| d.labels(&format!("Subject {k}")).contains("UNREAD")).count(), 0);
    d.g.now().lag = Default::default();
    d.open_again();
    d.calm();
    // a filter, and what it does to the mail there is
    slow(&d);
    let mut f = crate::more::FilterForm::from_json(&d.me, &serde_json::json!({ "criteria": { "subject": "Subject 4" }, "action": { "addLabelIds": ["STARRED"] } }));
    (f.was, f.apply_existing) = (serde_json::Value::Null, true);
    d.w.app.acts.push(Act::CreateFilter(Box::new(f)));
    d.w.frame(vec![]);
    d.close();
    assert_eq!(d.g.now().filters.len(), 1);
    assert_eq!(d.labels("Subject 4"), "INBOX,STARRED");
}

/// The window is closed right after "Send", in the middle of writing, and without a connection.
#[test]
fn closed_with_unsent_mail() {
    let mut d = desk("closing", |s| mails(s, 3), |s| s.undo_send = 20);
    d.send("Just sent", "bye");
    d.w.run(0.6);
    d.write_to("noa@x.com", "In the middle");
    d.w.write("half a sen");
    d.close_and_open();
    d.calm();
    // the one is out, the other a draft: nothing pops up
    assert_eq!((d.sent().len(), d.drafts()), (1, vec![("In the middle".to_string(), "half a sen".to_string())]));
    assert_eq!((d.app().composes.len(), d.app().sends.len(), d.app().store.keys().len()), (0, 0, 0));
    assert_eq!(d.w.toast(), "");

    // offline: both are there again, and go on
    d.g.now().offline = true;
    d.send("From the plane", "soon");
    d.waits(1);
    d.write_to("noa@x.com", "Also in the plane");
    d.w.write("some words");
    d.w.run(4.0);
    d.close();
    assert_eq!((d.sent().len(), d.app().store.keys().len()), (1, 2));
    d.g.now().offline = false;
    // (time to look before it's out)
    d.g.trouble("drafts/send", &[Late(1500)]);
    d.open_again();
    assert_eq!((d.compose().subject.as_str(), d.compose().body.as_str()), ("Also in the plane", "some words"));
    assert!(d.app().toasts.iter().any(|t| t.text == "A message wasn't sent or saved last time. Here it is again."), "{:?}", d.app().toasts.iter().map(|t| &t.text).collect::<Vec<_>>());
    d.w.shot("restored");
    assert!(d.w.until(20.0, |a| a.sends.iter().all(|s| matches!(s.at, crate::sending::State::Sent(..)))));
    d.w.run(0.5);
    assert_eq!(d.sent().iter().filter(|m| m.subject == "From the plane").count(), 1);
    // (and it's saved in Gmail now)
    assert!(d.w.until(20.0, |a| a.composes[0].saved_note == "Draft saved"));
    assert_eq!(d.drafts().len(), 2);

    // four at once don't cover the screen
    d.w.key("Escape");
    d.w.run(2.0);
    d.calm();
    d.g.now().offline = true;
    for k in 0..4 {
        // (a click beside the messages: from there on, c is a shortcut again)
        d.w.click(egui::pos2(800.0, 90.0));
        d.w.run(0.3);
        d.write_to("noa@x.com", &format!("Many {k}"));
        d.w.write("words");
        d.w.run(3.5);
    }
    d.close();
    d.g.now().offline = false;
    d.open_again();
    assert_eq!((d.app().composes.len(), d.app().composes.iter().filter(|c| c.minimized).count()), (4, 4));
    assert!(d.app().toasts.iter().any(|t| t.text == "4 messages weren't sent or saved last time. Here they are again."));
    d.w.shot("restored-four");
}
