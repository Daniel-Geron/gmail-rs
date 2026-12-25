//! The whole app, used like a person would (drive.rs), with a stand-in for Gmail behind it
//! (fake.rs): what's on the screen, what becomes of it in Gmail, and how much of Gmail's units
//! that takes.

use crate::app::{Act, App};
use crate::config::{AccountInfo, Settings};
use crate::drive::Win;
use crate::fake::{Fake, State};
use crate::keep::tests::scratch;
use crate::mail::{Account, Folder};
use crate::model::*;
use std::sync::atomic::Ordering::SeqCst;

/// App seconds in a real one.
pub(crate) const SPEED: f64 = 4.0;

pub(crate) struct Desk {
    pub(crate) w: Win,
    pub(crate) g: Fake,
    pub(crate) me: String,
}

impl Drop for Desk {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.w.tell(self.me.split('@').next().unwrap_or_default());
        }
        self.w.app.store.delete();
    }
}

pub(crate) fn account(g: &Fake, me: &str) -> Account {
    let info = AccountInfo { email: me.into(), name: "Dana Levi".into(), ..Default::default() };
    // (the name and picture would come from another server)
    Account { info, api: Some(g.api()), profile_checked: 1.0, contacts_asked: true, ..Default::default() }
}

/// A window with one account, whose mailbox `fill` fills.
pub(crate) fn desk(name: &str, fill: impl FnOnce(&mut State), set: impl FnOnce(&mut Settings)) -> Desk {
    let mut d = starting(name, fill, set);
    d.calm();
    d
}

/// The settings a test begins with. `GM_TEST_COLORS=grape`, `GM_TEST_THEME=light`: for pictures of
/// it in other colors.
fn settings(accounts: Vec<AccountInfo>) -> Settings {
    let mut s = Settings { active: accounts[0].email.clone(), accounts, notifications: false, images: false, ..Default::default() };
    if let Ok(c) = std::env::var("GM_TEST_COLORS") {
        s.colors = c;
    }
    match std::env::var("GM_TEST_THEME").as_deref() {
        Ok("light") => s.theme = crate::config::ThemePref::Light,
        Ok("dark") => s.theme = crate::config::ThemePref::Dark,
        _ => {}
    }
    s
}

/// ... at the very start, before anything has come.
pub(crate) fn starting(name: &str, fill: impl FnOnce(&mut State), set: impl FnOnce(&mut Settings)) -> Desk {
    let g = Fake::start();
    let me = format!("dana.{name}@gmail.com");
    {
        let mut s = g.now();
        s.me = me.clone();
        fill(&mut s);
        // (what the test asks about is what happens from here on)
        s.used = 0.0;
    }
    let a = account(&g, &me);
    let mut s = settings(vec![a.info.clone()]);
    set(&mut s);
    let store = scratch(name);
    let w = Win::new(SPEED, |ctx| App::with(ctx, s, None, vec![a], store));
    Desk { w, g, me }
}

/// A window with two accounts, "dana.<name>" and "work.<name>", and the stand-in for the second.
pub(crate) fn two_accounts(name: &str, first: impl FnOnce(&mut State), second: impl FnOnce(&mut State), set: impl FnOnce(&mut Settings)) -> (Desk, Fake) {
    let (g, g2) = (Fake::start(), Fake::start());
    let (me, work) = (format!("dana.{name}@gmail.com"), format!("work.{name}@gmail.com"));
    let mut accts = vec![account(&g, &me), account(&g2, &work)];
    accts[1].info.name = "Dana at work".into();
    {
        let mut s = g.now();
        s.me = me.clone();
        first(&mut s);
        s.used = 0.0;
    }
    {
        let mut s = g2.now();
        s.me = work.clone();
        // (ids are only unique in their own mailbox, but the real ones look different, too)
        s.next = 5000;
        second(&mut s);
        s.used = 0.0;
    }
    let mut s = settings(accts.iter().map(|a| a.info.clone()).collect());
    set(&mut s);
    let store = scratch(name);
    let w = Win::new(SPEED, |ctx| App::with(ctx, s, None, accts, store));
    let mut d = Desk { w, g, me };
    d.calm();
    (d, g2)
}

/// Mail from `n` people, a minute apart: "Subject 0" is the newest. Every third one is unread.
pub(crate) fn mails(s: &mut State, n: usize) {
    for k in 0..n {
        let labels: &[&str] = if k % 3 == 0 { &["INBOX", "UNREAD"] } else { &["INBOX"] };
        s.mail_from(&format!("Person {k} <p{k}@x.com>"), &format!("Subject {k}"), &format!("Text of mail {k}."), None, labels, k as i64 + 1);
    }
}

impl Desk {
    pub(crate) fn app(&self) -> &App {
        &self.w.app
    }

    /// Until nothing is on its way.
    pub(crate) fn calm(&mut self) {
        let quiet = |a: &App| {
            // (an account that isn't on screen isn't looked at yet)
            let known = |i: usize, x: &Account| x.history > 0 || x.signed_out() || i != a.cur && !a.folder.is_unified();
            // (signing in waits for a browser)
            (a.hub.jobs.load(SeqCst) == 0 || a.signing_in.is_some() && a.hub.busy.load(SeqCst) == 0)
                && a.recent.iter().all(|r| r.until.is_finite())
                && a.accts.iter().enumerate().all(|(i, x)| !x.polling && !x.clips.busy() && (x.looks.is_empty() || x.signed_out()) && known(i, x) && x.lists.values().all(|l| !l.loading))
        };
        assert!(self.w.until(40.0, quiet), "it never comes to rest");
        self.w.run(0.8);
        assert!(self.w.until(40.0, quiet), "it never comes to rest");
    }

    /// Units used by what `f` does. (What it asked for can be read when a test fails.)
    pub(crate) fn units(&mut self, f: impl FnOnce(&mut Desk)) -> f64 {
        let was = self.g.now().used;
        self.g.now().log.clear();
        f(self);
        let g = self.g.now();
        g.log.iter().for_each(|l| println!("  {l}"));
        g.used - was
    }

    pub(crate) fn rows(&self) -> Vec<String> {
        self.app().list().map(|l| l.threads.iter().map(|t| t.subject.clone()).collect()).unwrap_or_default()
    }

    pub(crate) fn row(&self, subject: &str) -> Option<ThreadSummary> {
        self.app().list().and_then(|l| l.threads.iter().find(|t| t.subject == subject).cloned())
    }

    /// The labels in Gmail of the conversation with this subject.
    pub(crate) fn labels(&self, subject: &str) -> String {
        let g = self.g.now();
        let t = g.mail.iter().find(|m| crate::mime::decode_words(m.read().subject.as_str()) == subject).map(|m| m.thread.clone()).unwrap_or_else(|| panic!("no mail {subject:?}"));
        g.labels_of(&t)
    }

    pub(crate) fn go(&mut self, f: Folder) {
        self.w.app.acts.push(Act::Go(f));
        self.w.run(0.1);
        self.calm();
    }
}

#[test]
fn starting_and_refreshing_cost_little() {
    let mut d = desk(
        "start",
        |s| {
            mails(s, 60);
            for k in 0..20 {
                let m = s.mail_from("Ron <ron@x.com>", &format!("Talk {k}"), "one", None, &["INBOX"], k);
                s.mail_from("Noa <noa@x.com>", &format!("Re: Talk {k}"), "two", Some(&m.thread), &["INBOX"], k);
            }
        },
        |_| {},
    );
    assert_eq!(d.rows().len(), 50);
    assert_eq!(d.g.now().refused, 0);
    let start = d.g.now().used;
    assert!(start < 1500.0, "{start} units for the start");
    let refresh = d.units(|d| {
        d.w.key("F5");
        d.calm();
    });
    assert!(refresh < 50.0, "{refresh} units for a refresh");
    // looking for news for a minute
    let idle = d.units(|d| d.w.run(60.0));
    assert!(idle < 40.0, "{idle} units for a minute of nothing");
}

#[test]
fn news_from_elsewhere() {
    let mut d = desk("news", |s| mails(s, 30), |_| {});
    let first = d.row("Subject 0").unwrap();
    assert!(first.unread());
    // read on the phone
    let read = d.units(|d| {
        d.g.now().relabel(&first.messages[0].id, &[], &["UNREAD"]);
        assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| !l.threads[0].unread())));
        d.calm();
    });
    assert!(read < 40.0, "{read} units for one mail read elsewhere");
    // a new mail, and an answer in an old conversation
    d.w.keys(&["J", "J", "J"]);
    assert_eq!(d.app().cursor, Some(2));
    let new = d.units(|d| {
        d.g.now().mail_from("Noa <noa@x.com>", "Fresh", "just now", None, &["INBOX", "UNREAD"], 0);
        assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].subject == "Fresh")));
        d.calm();
    });
    assert!(new < 80.0, "{new} units for a new mail");
    assert_eq!(d.rows()[d.app().cursor.unwrap()], "Subject 2", "the cursor stays at its mail");
    let old = d.row("Subject 20").unwrap();
    d.g.now().mail_from("Person 20 <p20@x.com>", "Re: Subject 20", "one more thing", Some(&old.id), &["INBOX", "UNREAD"], 0);
    let id = old.id.clone();
    assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].id == id && l.threads[0].messages.len() == 2)));
    d.calm();
    assert_eq!(d.rows().iter().filter(|s| *s == "Subject 20").count(), 1);
    // deleted for good, and moved to the trash
    let (a, b) = (d.row("Subject 5").unwrap().messages[0].id.clone(), d.row("Subject 6").unwrap().messages[0].id.clone());
    d.g.now().delete(&a);
    d.g.now().relabel(&b, &["TRASH"], &[]);
    assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| !l.threads.iter().any(|t| t.subject == "Subject 5" || t.subject == "Subject 6"))));
    // a label made elsewhere
    d.calm();
    {
        let mut g = d.g.now();
        g.labels.push(serde_json::json!({ "id": "Label_77", "name": "Work", "type": "user" }));
        let id = g.mail.iter().find(|m| m.read().subject == "Subject 3").unwrap().id.clone();
        g.relabel(&id, &["Label_77"], &[]);
    }
    assert!(d.w.until(20.0, |a| a.accts[0].label("Label_77").is_some() && a.list().is_some_and(|l| l.threads.iter().any(|t| t.has("Label_77")))));
    // the PC slept for a week: Gmail doesn't have the history any more
    d.calm();
    {
        let mut g = d.g.now();
        g.mail_from("Noa <noa@x.com>", "While you were away", "hi", None, &["INBOX"], 0);
        g.oldest = g.at;
    }
    assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].subject == "While you were away")));
    d.calm();
    d.w.shot("news");
}

#[test]
fn what_is_done_here_and_taken_back() {
    let mut d = desk("changes", |s| mails(s, 12), |_| {});
    d.go(Folder::Inbox);
    assert_eq!(d.rows().len(), 12);

    // archived with e, and back with z
    d.w.keys(&["J", "J"]);
    assert_eq!(d.app().cursor, Some(1));
    d.w.press('e');
    assert!(!d.rows().contains(&"Subject 1".to_string()));
    d.calm();
    assert_eq!(d.labels("Subject 1"), "");
    assert!(!d.rows().contains(&"Subject 1".to_string()));
    d.w.run(0.1);
    assert_eq!(d.w.toast(), "Conversation archived.");
    d.w.press('z');
    assert_eq!(d.rows()[1], "Subject 1", "back in its place");
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.rows()[1].as_str()), ("INBOX", "Subject 1"));

    // deleted with # and back: into the inbox again
    d.w.app.cursor = Some(0);
    d.w.frame(vec![egui::Event::Text("#".into())]);
    d.w.run(0.1);
    assert_eq!(d.rows()[0], "Subject 1");
    d.calm();
    assert_eq!(d.labels("Subject 0"), "TRASH,UNREAD");
    d.w.tap("Undo");
    d.calm();
    assert_eq!((d.labels("Subject 0").as_str(), d.rows()[0].as_str()), ("INBOX,UNREAD", "Subject 0"));

    // "Undo" before Gmail has even answered
    d.g.now().lag = std::time::Duration::from_millis(300);
    d.w.app.cursor = Some(0);
    d.w.frame(vec![egui::Event::Text("#".into())]);
    d.w.run(0.1);
    d.w.press('z');
    assert_eq!(d.rows()[0], "Subject 0");
    d.g.now().lag = Default::default();
    d.calm();
    assert_eq!((d.labels("Subject 0").as_str(), d.rows()[0].as_str()), ("INBOX,UNREAD", "Subject 0"));

    // spam, star, important, read
    d.w.app.cursor = Some(2);
    d.w.frame(vec![egui::Event::Text("!".into())]);
    d.calm();
    assert_eq!(d.labels("Subject 2"), "SPAM");
    d.w.press('z');
    d.calm();
    assert_eq!(d.labels("Subject 2"), "INBOX");
    d.w.app.cursor = Some(2);
    d.w.press('s');
    d.calm();
    assert_eq!(d.labels("Subject 2"), "INBOX,STARRED");
    d.w.press('s');
    d.calm();
    assert_eq!(d.labels("Subject 2"), "INBOX");
    d.w.app.cursor = Some(3);
    d.w.key("shift+I");
    d.calm();
    assert_eq!(d.labels("Subject 3"), "INBOX");
    d.w.app.cursor = Some(3);
    d.w.key("shift+U");
    d.calm();
    assert_eq!(d.labels("Subject 3"), "INBOX,UNREAD");

    // three at once
    d.w.app.cursor = Some(4);
    for _ in 0..3 {
        d.w.press('x');
        d.w.press('j');
    }
    assert_eq!(d.app().selected.len(), 3);
    d.w.press('e');
    d.calm();
    for k in 4..7 {
        assert!(!d.labels(&format!("Subject {k}")).contains("INBOX"));
    }
    assert_eq!(d.w.toast(), "3 conversations archived.");
    d.w.press('z');
    d.calm();
    for k in 4..7 {
        assert!(d.labels(&format!("Subject {k}")).contains("INBOX"));
    }
    assert_eq!(d.rows(), (0..12).map(|k| format!("Subject {k}")).collect::<Vec<_>>());
}

/// "Delete forever" and "Empty Trash now" delete what's in the trash, and not the other
/// messages of the same conversations.
#[test]
fn emptying_the_trash_spares_the_rest() {
    let mut d = desk(
        "trash",
        |s| {
            for k in 0..3 {
                let m = s.mail_from("Ron <ron@x.com>", &format!("Talk {k}"), "keep me", None, &["INBOX"], 10 + k);
                s.mail_from("Ron <ron@x.com>", &format!("Re: Talk {k}"), "away with me", Some(&m.thread), &["TRASH"], k);
            }
            s.mail_from("Noa <noa@x.com>", "Only trash", "x", None, &["TRASH"], 1);
        },
        |_| {},
    );
    assert_eq!(d.rows().len(), 3);
    d.go(Folder::Label(TRASH.into()));
    assert_eq!(d.rows().len(), 4);
    d.w.app.acts.push(Act::DeleteForever(vec![d.row("Talk 1").unwrap().id]));
    d.w.run(0.1);
    d.calm();
    assert_eq!((d.labels("Talk 1").as_str(), d.rows().len()), ("INBOX", 3));
    d.w.app.acts.push(Act::EmptyFolder(TRASH.into()));
    d.w.run(0.1);
    d.calm();
    assert_eq!(d.rows().len(), 0);
    assert_eq!(d.g.now().mail.iter().map(|m| m.labels.join(",")).collect::<Vec<_>>(), ["INBOX"; 3]);
    d.go(Folder::All);
    assert_eq!(d.rows().len(), 3);
    assert!(d.w.app.popup.is_none() && d.w.app.accts[0].error.is_none());
}

// ------------------------------------------------------------------ writing and sending

impl Desk {
    /// Writes a new message with the keyboard, up to its text.
    pub(crate) fn write_to(&mut self, to: &str, subject: &str) -> u64 {
        // (one that was closed just now may still be there until it's saved)
        let last = |d: &Desk| d.app().composes.last().map(|c| c.id);
        let was = last(self);
        self.w.press('c');
        assert!(last(self).is_some() && last(self) != was, "c opens a message");
        self.w.run(0.6);
        self.w.write(to);
        self.w.key("Enter");
        self.w.key("Tab");
        self.w.write(subject);
        self.w.key("Tab");
        let c = self.app().composes.last().unwrap();
        assert_eq!((c.to.list.len(), c.subject.as_str(), c.to.typing.as_str()), (1, subject, ""));
        assert!(self.w.ctx.memory(|m| m.focused()) == c.ui.body_id, "the cursor is in the text");
        c.id
    }

    pub(crate) fn sent(&self) -> Vec<Message> {
        self.g.now().sent().iter().map(|m| m.read()).collect()
    }

    /// Until everything that was sent is out.
    pub(crate) fn gone(&mut self) {
        assert!(self.w.until(30.0, |a| a.sends.iter().all(|s| matches!(s.at, crate::sending::State::Sent(..)))), "not sent: {:?}", self.w.toast());
        self.calm();
    }
}

#[test]
fn written_by_keyboard() {
    let mut d = desk("keyboard", |s| mails(s, 3), |s| s.undo_send = 5);
    d.write_to("ron@x.com", "Shopping");
    d.w.key("ctrl+B");
    d.w.write("Bold");
    d.w.key("ctrl+B");
    d.w.write(" and plain.\nשלום, זו שורה בעברית עם English.\n");
    d.w.key("ctrl+shift+Num8");
    println!("{:?} sel {:?}", d.app().composes[0].body, d.app().composes[0].ui.sel);
    d.w.write("milk\neggs");
    println!("{:?} sel {:?}", d.app().composes[0].body, d.app().composes[0].ui.sel);
    d.w.shot("written");
    d.w.key("ctrl+Enter");
    d.w.run(1.0);
    assert!(d.sent().is_empty(), "Undo is offered for 5 seconds");
    d.gone();
    let sent = d.sent();
    assert_eq!(sent.len(), 1);
    let html = sent[0].html.clone().unwrap();
    assert!(html.contains("<b>Bold</b> and plain.") && html.contains("<ul><li style=\"margin-left:15px\">milk</li>") && html.contains("rtl"), "{html}");
}

impl Desk {
    pub(crate) fn compose(&self) -> &crate::compose::Compose {
        self.app().composes.last().expect("a message is being written")
    }

    /// The drafts in Gmail: their subject and text.
    pub(crate) fn drafts(&self) -> Vec<(String, String)> {
        self.g.now().drafts.values().map(|m| m.read()).map(|m| (m.subject.clone(), m.text.clone().unwrap_or_default())).collect()
    }

    pub(crate) fn file(&self, name: &str, data: &[u8]) -> std::path::PathBuf {
        let dir = crate::config::test_folder(&format!("files-{}", self.me));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p
    }
}

#[test]
fn a_draft_and_its_file() {
    let mut d = desk("draft", |s| mails(s, 5), |_| {});
    let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(7919) >> 3) as u8).collect();
    let id = d.write_to("ron@x.com", "Plan");
    d.w.key("ctrl+I");
    d.w.write("first");
    d.w.key("ctrl+I");
    d.w.write(" version");
    let f = d.file("data.bin", &data);
    d.w.app.attach(id, vec![f], false);
    assert!(d.w.until(10.0, |a| a.composes.iter().any(|c| c.files.len() == 1)));
    d.w.key("Escape");
    assert!(d.w.until(20.0, |a| a.composes.is_empty()), "Esc saves and closes it");
    d.calm();
    assert_eq!(d.w.said(), "Draft saved.");
    assert!(d.app().store.keys().is_empty());
    assert_eq!(d.drafts().len(), 1);
    // from Drafts
    d.w.press('g');
    d.w.press('d');
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.rows(), ["Plan"]);
    d.w.shot("drafts");
    d.w.tap("Plan");
    assert!(d.w.until(10.0, |a| a.composes.len() == 1 && !a.composes[0].waiting()), "it opens again: {} open, waiting {:?}, toast {:?}, error {:?}, open {:?}", d.app().composes.len(), d.app().composes.first().map(|c| c.files.iter().map(|f| (f.size, f.data.len(), f.from.clone())).collect::<Vec<_>>()), d.w.toast(), d.app().thread_error, d.app().open);
    let c = d.compose();
    assert_eq!((c.body.as_str(), c.inline, c.files.len()), ("first version", false, 1));
    assert!(*c.files[0].data == data);
}

#[test]
fn taken_back_and_sent_again() {
    let mut d = desk("undo", |s| mails(s, 3), |_| {});
    let id = d.write_to("ron@x.com", "Second thoughts");
    d.w.write("too early");
    d.w.tap("Send");
    d.w.until_seen(20.0, "Message sent");
    assert_eq!(d.app().composes.len(), 0);
    d.w.tap("Undo");
    assert_eq!((d.compose().id, d.compose().body.as_str()), (id, "too early"));
    d.w.run(8.0);
    assert!(d.sent().is_empty(), "it went out all the same");
    // the cursor is back in the text
    d.w.write(", and more");
    assert_eq!(d.compose().body, "too early, and more");
    d.w.key("ctrl+Enter");
    d.w.run(1.0);
    d.w.key("ctrl+Z");
    assert_eq!(d.compose().body, "too early, and more", "Ctrl+Z takes it back as well");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent();
    assert_eq!((sent.len(), d.drafts().len()), (1, 0));
    assert!(sent[0].text.as_ref().unwrap().contains("too early, and more"));
    assert!(d.app().store.keys().is_empty());
}

/// What gets in the way of sending, and what the app makes of it.
#[test]
fn trouble_while_sending() {
    use crate::fake::Trouble::*;
    let mut d = desk("trouble", |s| mails(s, 3), |s| s.undo_send = 0);
    // Gmail refuses an address: the message is open again, with the reason
    d.write_to("ron@x.com", "Refused");
    d.w.write("hi");
    d.g.trouble("drafts/send", &[Status(400, "Invalid To header")]);
    d.w.key("ctrl+Enter");
    assert!(d.w.until(20.0, |a| a.popup.is_some()));
    d.w.run(0.5);
    assert!(d.w.sees("Your message wasn't sent") && d.w.sees("Gmail doesn't accept an address"), "{:?}", d.w.texts());
    d.w.shot("refused");
    d.w.tap("OK");
    assert_eq!(d.compose().body, "hi");
    assert!(d.sent().is_empty());
    d.w.run(0.5);
    // (the cursor is where the trouble is)
    d.w.key("Tab");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);

    // no units left in this minute (a second PC, or the notifier, used them)
    d.g.now().limit = 0.0;
    d.write_to("ron@x.com", "No units");
    d.w.write("patience");
    d.w.key("ctrl+Enter");
    d.w.run(6.0);
    assert_eq!(d.sent().len(), 1);
    assert!(d.g.now().refused > 0);
    d.g.now().limit = 6000.0;
    d.gone();
    assert_eq!(d.sent().len(), 2);

    // the connection breaks after the message went out: not twice
    d.g.trouble("drafts/send", &[NoAnswer]);
    d.write_to("ron@x.com", "Lost answer");
    d.w.write("once");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().iter().filter(|m| m.subject == "Lost answer").count(), 1);

    // offline
    d.g.now().offline = true;
    d.write_to("ron@x.com", "Offline");
    d.w.write("from the train");
    d.w.key("ctrl+Enter");
    assert!(d.w.until(30.0, |a| a.sends.iter().any(|s| s.waits())));
    d.w.run(0.3);
    assert!(d.w.toast().starts_with("You're offline."), "{:?}", d.w.toast());
    d.w.shot("offline");
    d.w.tap("Outbox");
    d.w.run(0.5);
    d.w.shot("outbox");
    assert!(d.w.sees("Offline"));
    d.w.key("Escape");
    d.w.run(15.0);
    d.g.now().offline = false;
    // by itself, as soon as anything else gets through
    assert!(d.w.until(40.0, |a| a.sends.iter().all(|s| !s.waits())), "it goes out when the connection is back");
    d.gone();
    assert_eq!(d.sent().iter().filter(|m| m.subject == "Offline").count(), 1);
    assert_eq!(d.w.said(), "Message sent");

    // signed out: it waits, and goes when the account is back
    let api = d.w.app.accts[0].api.take();
    d.w.app.share_apis();
    d.write_to("ron@x.com", "Signed out");
    d.w.write("later");
    d.w.key("ctrl+Enter");
    assert!(d.w.until(30.0, |a| a.sends.iter().any(|s| s.waits())));
    d.w.run(0.3);
    assert!(d.w.toast().contains("signed out") && d.w.sees("Sign in"), "{:?}", d.w.toast());
    d.w.shot("signed-out");
    d.w.app.accts[0].api = api;
    d.w.app.share_apis();
    let me = d.me.clone();
    d.w.app.try_again(&me);
    d.gone();
    assert_eq!(d.sent().iter().filter(|m| m.subject == "Signed out").count(), 1);
    assert_eq!(d.drafts().len(), 0);
    assert!(d.app().store.keys().is_empty());
}

#[test]
fn answering_in_a_conversation() {
    let mut d = desk(
        "answer",
        |s| {
            mails(s, 3);
            let me = s.me.clone();
            let m = s.put(&format!("From: Ron Cohen <ron@x.com>\r\nTo: Dana <{me}>, Noa <noa@x.com>\r\nCc: Boss <boss@x.com>\r\nSubject: Plan\r\nMessage-ID: <plan1@x.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nWhat do you think?"), None, &["INBOX", "UNREAD"], chrono::Utc::now().timestamp_millis() - 3_600_000);
            assert!(m.thread == m.id);
        },
        |s| s.undo_send = 5,
    );
    d.w.tap("Plan");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.calm();
    assert_eq!(d.labels("Plan"), "INBOX", "it's read now");
    d.w.shot("answer-1");
    // Reply all by mouse
    d.w.tap("Reply all");
    d.w.run(0.5);
    let c = d.compose();
    assert!(c.inline);
    let emails = |p: &crate::compose::People| p.list.iter().map(|a| a.email.clone()).collect::<Vec<_>>();
    assert_eq!((emails(&c.to), emails(&c.cc)), (vec!["ron@x.com".to_string()], vec!["noa@x.com".to_string(), "boss@x.com".to_string()]));
    d.w.write("Good idea");
    // saved by itself: there's one draft, and the conversation doesn't show it twice
    assert!(d.w.until(20.0, |a| a.composes[0].saved_note == "Draft saved"));
    d.calm();
    d.w.run(12.0);
    assert_eq!((d.drafts().len(), d.app().composes.len(), d.app().shown_messages().len()), (1, 1, 1));
    d.w.shot("answer-2");
    d.w.tap("Send");
    d.w.run(0.3);
    assert_eq!(d.app().shown_messages().len(), 2, "at once in the conversation");
    d.w.shot("answer-3");
    d.gone();
    assert_eq!((d.app().shown_messages().len(), d.drafts().len(), d.sent().len()), (2, 0, 1));
    let sent = d.sent().remove(0);
    let first = d.g.now().mail.iter().find(|m| m.read().subject == "Plan").unwrap().read();
    assert_eq!((sent.thread_id.as_str(), sent.in_reply_to.as_str(), sent.subject.as_str()), (first.thread_id.as_str(), "<plan1@x.com>", "Re: Plan"));
    assert_eq!(sent.cc.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["noa@x.com", "boss@x.com"]);
    d.w.run(10.0);
    assert_eq!(d.app().shown_messages()[1], sent.id, "and it's Gmail's own");
    // the list has both
    d.w.press('u');
    d.w.run(0.5);
    assert_eq!(d.row("Plan").unwrap().messages.len(), 2);
    assert_eq!(d.rows()[d.app().cursor.unwrap()], "Plan", "the cursor is where one was");
    d.w.shot("answer-4");

    // forwarded by keyboard, closed with Esc, and discarded from the conversation
    d.w.tap("Plan");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.w.run(0.5);
    d.w.press('f');
    d.w.run(0.5);
    assert!(d.compose().subject.starts_with("Fwd:") && d.compose().ui.reveal == 0);
    d.w.write("noa@x.com");
    d.w.key("Enter");
    assert!(d.w.until(20.0, |a| a.composes[0].saved_note == "Draft saved"));
    assert_eq!(d.drafts().len(), 1);
    d.w.key("ctrl+shift+D");
    d.w.run(0.3);
    assert_eq!((d.app().composes.len(), d.w.toast().as_str()), (0, "Draft discarded"));
    d.w.tap("Undo");
    d.w.run(0.3);
    assert_eq!(d.compose().to.list[0].email, "noa@x.com");
    d.w.key("ctrl+shift+D");
    d.calm();
    assert_eq!((d.drafts().len(), d.sent().len()), (0, 1));
    assert!(d.app().store.keys().is_empty());
}
