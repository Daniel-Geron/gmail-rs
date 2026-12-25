//! Writing and sending against real Gmail, only to yourself: the whole window with its keyboard,
//! but without showing it. Runs only when asked for, with settings of its own, and puts
//! everything it made into the trash again:
//! `GM_LIVE=<one of your signed-in addresses> GM_LIVE_DIR=<empty folder>
//! build.ps1 "test -- --ignored live:: --nocapture --test-threads 1" -Debug`

use crate::api::Api;
use crate::app::{Act, App, Popup};
use crate::backend::App as _;
use crate::compose::{Compose, Kind};
use crate::config::{AccountInfo, Settings};
use crate::drive::Win;
use crate::keep::Store;
use crate::mime::Part;
use crate::model::*;
use crate::outbox::{self, Out};
use crate::rich::{BOLD, ITALIC};
use crate::sending::State;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Live {
    w: Win,
    /// for looking at what became of it, next to the app's own
    api: Api,
    info: AccountInfo,
    dir: PathBuf,
    /// in every subject
    tag: String,
    /// where the mailbox's history was when the test started
    start: u64,
    /// message -> its subject and conversation, for what came into being since then
    seen: std::cell::RefCell<std::collections::HashMap<String, (String, String)>>,
}

fn wait(secs: f64) {
    std::thread::sleep(Duration::from_secs_f64(secs));
}

fn setup() -> Option<Live> {
    let (Ok(email), Ok(dir)) = (std::env::var("GM_LIVE"), std::env::var("GM_LIVE_DIR")) else { return None };
    crate::config::follow_env();
    let mut s = Settings::load();
    let client = crate::config::load_client().expect("client");
    let dir = PathBuf::from(dir).join(format!("{:x}", crate::mime::random()));
    // SAFETY: this test runs alone
    unsafe {
        std::env::set_var("GMAIL_CLIENT_ID", &client.id);
        std::env::set_var("GMAIL_CLIENT_SECRET", &client.secret);
        std::env::set_var("APPDATA", &dir);
        std::env::set_var("LOCALAPPDATA", &dir);
    }
    assert!(crate::config::data_dir().starts_with(&dir));
    s.accounts.retain(|a| a.email.eq_ignore_ascii_case(&email));
    s.active = s.accounts[0].email.clone();
    (s.notifications, s.images, s.undo_send) = (false, false, 5);
    s.signature.clear();
    s.save();
    let info = s.accounts[0].clone();
    let api = Api::new(client, crate::auth::stored_refresh_token(&info.email).expect("signed in"));
    let tag = format!("gmail-rs test {:x}", chrono::Local::now().timestamp());
    let start = api.profile().expect("online").1;
    Some(Live { w: Win::new(1.0, App::new), api, info, dir, tag, start, seen: Default::default() })
}

impl Drop for Live {
    /// Whatever happened, nothing of it stays in the mailbox.
    fn drop(&mut self) {
        let made = self.made("");
        let drafts = self.api.ask("drafts?maxResults=500").unwrap_or_default();
        for d in drafts["drafts"].as_array().into_iter().flatten() {
            if let Some((id, _)) = made.iter().find(|m| d["message"]["id"] == m.0.as_str()) {
                eprintln!("cleaning up: a draft was left over ({})", self.seen.borrow()[id].0);
                let _ = self.api.delete_draft(d["id"].as_str().unwrap_or(""));
            }
        }
        let mut threads: Vec<String> = made.into_iter().map(|m| m.1).collect();
        threads.sort();
        threads.dedup();
        let _ = self.api.trash_threads(&threads, false);
        let log = std::fs::read_to_string(self.dir.join("gmail-rs").join("send.log")).unwrap_or_default();
        eprintln!("---- send.log\n{log}----");
    }
}

impl Live {
    fn subject(&self, what: &str) -> String {
        format!("{}: {what}", self.tag)
    }

    /// Every message made since the test started with this in its subject: its id and
    /// conversation. (The history costs next to nothing, and has all of them.)
    fn made(&self, what: &str) -> Vec<(String, String)> {
        let Ok(h) = self.api.history(self.start) else { panic!("no history") };
        let mut seen = self.seen.borrow_mut();
        for (id, _) in &h.added {
            if !seen.contains_key(id) {
                if let Ok(v) = self.api.message_meta(id) {
                    let subject = v["payload"]["headers"].as_array().into_iter().flatten().find(|h| h["name"] == "Subject").and_then(|h| h["value"].as_str()).unwrap_or("");
                    seen.insert(id.clone(), (crate::mime::decode_words(subject), v["threadId"].as_str().unwrap_or("").to_string()));
                }
            }
        }
        let mut all: Vec<&(String, Vec<String>)> = h.added.iter().collect();
        all.dedup_by(|a, b| a.0 == b.0);
        all.iter().filter_map(|(id, _)| seen.get(id).filter(|s| s.0.contains(&self.tag) && s.0.contains(what)).map(|s| (id.clone(), s.1.clone()))).collect()
    }

    /// Every message with this in its subject, as Gmail has it now, in one of its labels.
    fn there(&self, label: &str, what: &str) -> Vec<Message> {
        let get = |id: &str| self.api.ask(&format!("messages/{id}?format=full")).ok().map(|v| crate::mime::message(&v));
        self.made(&self.subject(what)).iter().filter_map(|m| get(&m.0)).filter(|m| m.has(label) && !m.has(TRASH)).collect()
    }

    /// The one message that was sent with this subject. (A second one gets time to turn up.)
    fn one(&self, what: &str) -> Message {
        let mut all = vec![];
        for _ in 0..12 {
            all = self.there(SENT, what);
            if !all.is_empty() {
                break;
            }
            wait(1.0);
        }
        wait(3.0);
        let again = self.there(SENT, what);
        assert_eq!((all.len(), again.len()), (1, 1), "sent with \"{what}\"");
        assert!(self.there(DRAFT, what).is_empty(), "a draft of \"{what}\" is left");
        all.remove(0)
    }

    /// What's left in the folder for messages Gmail doesn't have.
    fn on_disk(&self) -> Vec<String> {
        self.w.app.store.flush();
        self.w.app.store.keys()
    }

    /// Writes a new message with the keyboard, up to its text.
    fn new_message(&mut self, what: &str) -> u64 {
        let n = self.w.app.composes.len();
        if n == 0 {
            self.w.press('c');
        } else {
            self.w.tap("Compose"); // (a "c" would go into the other one)
        }
        assert_eq!(self.w.app.composes.len(), n + 1, "c opens a message");
        self.w.run(0.3);
        let email = self.info.email.clone();
        self.w.write(&email);
        self.w.key("Enter");
        self.w.key("Tab");
        let s = self.subject(what);
        self.w.write(&s);
        self.w.key("Tab");
        let c = self.w.app.composes.last().unwrap();
        assert_eq!((c.to.list.len(), c.to.list[0].email.as_str(), c.subject.as_str(), c.to.typing.as_str()), (1, email.as_str(), s.as_str(), ""));
        assert!(self.w.ctx.memory(|m| m.focused()) == c.ui.body_id, "the cursor is in the text");
        c.id
    }

    fn msg(&self, id: u64) -> &Compose {
        self.w.app.composes.iter().find(|c| c.id == id).expect("still being written")
    }

    /// Ctrl+Enter, until Gmail has sent it. Returns its id there.
    fn send(&mut self) -> String {
        let n = self.w.app.sends.len();
        self.w.key("ctrl+Enter");
        assert_eq!(self.w.app.sends.len(), n + 1, "it's on its way: {:?}", self.w.toast());
        self.sent()
    }

    fn sent(&mut self) -> String {
        let key = self.w.app.sends.last().unwrap().c.key.clone();
        let t = Instant::now();
        let done = self.w.until(90.0, |a| a.sends.iter().find(|s| s.c.key == key).is_none_or(|s| matches!(s.at, State::Sent(..))));
        assert!(done, "not sent: {:?}", self.w.toast());
        eprintln!("  sent {:.1} s after the click; it says {:?}", t.elapsed().as_secs_f64(), self.w.toast());
        match self.w.app.sends.iter().find(|s| s.c.key == key).map(|s| &s.at) {
            Some(State::Sent(id, _)) => id.clone(),
            _ => String::new(),
        }
    }

    /// Looks at a conversation the way the user does.
    fn open(&mut self, thread: &str) {
        self.w.app.acts.push(Act::Open(thread.into()));
        let id = thread.to_string();
        assert!(self.w.until(30.0, |a| a.shown_now().is_some_and(|t| t.id == id)), "the conversation opens");
        self.w.settle();
    }
}

/// What the app relies on to ask Gmail for less: a list says which conversations changed, and so
/// does the history. (Prints ids' places only.)
#[test]
#[ignore]
fn what_a_list_says() {
    let Some(l) = setup() else { return };
    let list = || -> Vec<(String, String)> {
        let v = l.api.ask("threads?maxResults=8&labelIds=SENT").unwrap();
        v["threads"].as_array().unwrap().iter().map(|t| (t["id"].as_str().unwrap().into(), t["historyId"].as_str().unwrap_or("none").into())).collect()
    };
    let before = list();
    for (k, (id, h)) in before.iter().enumerate() {
        let t = l.api.ask(&format!("threads/{id}?format=minimal")).unwrap();
        eprintln!("{k}: list {h}, conversation {}", t["historyId"]);
    }
    // a change to one of the test's own mails
    let mine = before.iter().position(|(id, _)| l.api.thread(id).is_ok_and(|t| t.subject.contains("gmail-rs test"))).expect("a test mail among the last ones sent");
    let start = l.api.profile().unwrap().1;
    l.api.modify_threads(&[before[mine].0.clone()], &["STARRED"], &[]).unwrap();
    let after = list();
    eprintln!("starred {mine}: changed in the list: {:?}", before.iter().zip(&after).enumerate().filter(|(_, (a, b))| a != b).map(|(k, _)| k).collect::<Vec<_>>());
    let h = l.api.ask(&format!("history?startHistoryId={start}")).unwrap();
    for r in h["history"].as_array().into_iter().flatten() {
        let keys: Vec<&String> = r.as_object().unwrap().keys().collect();
        eprintln!("history {}, the conversation is at {}", r["id"], after.iter().find(|x| x.0 == before[mine].0).unwrap().1);
        eprintln!("history: {keys:?}, its conversation: {}, labels now {}, changed {}", r["messages"][0]["threadId"] == before[mine].0.as_str(), r["labelsAdded"][0]["message"]["labelIds"], r["labelsAdded"][0]["labelIds"]);
    }
    let start = l.api.profile().unwrap().1;
    l.api.modify_threads(&[before[mine].0.clone()], &[], &["STARRED"]).unwrap();
    let h = l.api.ask(&format!("history?startHistoryId={start}")).unwrap();
    for r in h["history"].as_array().into_iter().flatten() {
        eprintln!("unstarred: labels now {}, changed {}", r["labelsRemoved"][0]["message"]["labelIds"], r["labelsRemoved"][0]["labelIds"]);
    }
    // messages listed on their own, and one of them changed in bulk
    let v = l.api.ask("messages?maxResults=3&labelIds=SENT").unwrap();
    eprintln!("messages: {:?}", v["messages"][0].as_object().unwrap().keys().collect::<Vec<_>>());
}

/// What the trash does to a message's labels, one by one and in bulk; and deleting in bulk. On
/// mails made for this, which are gone afterwards.
#[test]
#[ignore]
fn what_the_trash_does() {
    let Ok(email) = std::env::var("GM_LIVE") else { return };
    crate::config::follow_env();
    let api = Api::new(crate::config::load_client().expect("client"), crate::auth::stored_refresh_token(&email).expect("signed in"));
    let raw = |n: u32, more: &str| format!("From: {email}\r\nTo: {email}\r\nSubject: gmail-rs test: trash\r\nMessage-ID: <trash{n}-{}@gmail-rs>\r\n{more}Content-Type: text/plain\r\n\r\nnumber {n}", crate::mime::random());
    let thread = api.put_in_inbox(raw(1, "").as_bytes()).unwrap();
    let labels = |what: &str| {
        let v = api.ask(&format!("threads/{thread}?format=minimal")).unwrap();
        eprintln!("{what:<34} {}", v["messages"].as_array().unwrap().iter().map(|m| format!("{} {}", if m["id"] == v["id"] { "first" } else { "other" }, m["labelIds"])).collect::<Vec<_>>().join(" | "));
        v["messages"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let one = std::slice::from_ref(&thread);
    labels("put into the inbox:");
    api.modify_threads(one, &["STARRED", "UNREAD"], &[]).unwrap();
    let ids = labels("starred, unread:");
    api.trash_threads(one, false).unwrap();
    labels("threads.trash:");
    let list = |q: &str| api.ask(q).unwrap()["messages"].as_array().map_or(0, |a| a.iter().filter(|m| m["threadId"] == thread.as_str()).count());
    eprintln!("listed without asking for the trash: {}, with it: {}", list("messages?maxResults=50"), list("messages?maxResults=50&labelIds=TRASH&includeSpamTrash=true"));
    api.trash_threads(one, true).unwrap();
    labels("threads.untrash:");
    let bulk = |add: &[&str], remove: &[&str]| api.put("messages/batchModify", &serde_json::json!({ "ids": ids, "addLabelIds": add, "removeLabelIds": remove }));
    eprintln!("batchModify +INBOX: {:?}", bulk(&["INBOX"], &[]).map(|_| ()));
    labels("");
    eprintln!("batchModify +TRASH: {:?}", bulk(&["TRASH"], &[]).map(|_| ()));
    labels("");
    eprintln!("batchModify +TRASH -INBOX: {:?}", bulk(&["TRASH"], &["INBOX"]).map(|_| ()));
    labels("");
    eprintln!("batchModify -TRASH +INBOX: {:?}", bulk(&["INBOX"], &["TRASH"]).map(|_| ()));
    labels("");
    eprintln!("batchModify +SPAM -INBOX: {:?}", bulk(&["SPAM"], &["INBOX"]).map(|_| ()));
    labels("");
    eprintln!("batchDelete: {:?}", api.put("messages/batchDelete", &serde_json::json!({ "ids": ids })).map(|_| ()));
    eprintln!("after it: {:?}", api.ask(&format!("threads/{thread}?format=minimal")).map(|_| "still there"));
}

/// What becomes of a draft whose message, or whose conversation, is put in the trash: how it
/// looks, whether it's listed, and whether it comes back. On a draft made for this, which is gone
/// afterwards. Nothing is sent.
#[test]
#[ignore]
fn what_a_discarded_draft_is() {
    let Ok(email) = std::env::var("GM_LIVE") else { return };
    crate::config::follow_env();
    let api = Api::new(crate::config::load_client().expect("client"), crate::auth::stored_refresh_token(&email).expect("signed in"));
    let raw = format!("From: {email}\r\nTo: {email}\r\nSubject: gmail-rs test: a draft\r\nContent-Type: text/plain\r\n\r\nnever sent");
    let d = api.save_draft(None, raw.as_bytes(), None, &|_| {}).unwrap();
    let look = |what: &str| {
        let has = |v: Result<serde_json::Value, String>, list: &str, id: &str| v.map(|v| v[list].as_array().is_some_and(|a| a.iter().any(|x| x["id"] == id)));
        eprintln!("{what:<28} labels {:?}", api.draft_labels(&d.id));
        eprintln!("{:<28} in drafts.list: {:?}, in the label: {:?}, there with the trash: {:?}, in the trash: {:?}", "", has(api.ask("drafts?maxResults=100"), "drafts", &d.id), has(api.ask("messages?maxResults=100&labelIds=DRAFT"), "messages", &d.msg), has(api.ask("messages?maxResults=100&labelIds=DRAFT&includeSpamTrash=true"), "messages", &d.msg), has(api.ask("messages?maxResults=100&labelIds=TRASH&includeSpamTrash=true"), "messages", &d.msg));
    };
    look("saved:");
    api.trash_message(&d.msg, false).unwrap();
    look("messages.trash:");
    api.trash_message(&d.msg, true).unwrap();
    look("messages.untrash:");
    let one = std::slice::from_ref(&d.thread);
    api.trash_threads(one, false).unwrap();
    look("threads.trash:");
    api.trash_threads(one, true).unwrap();
    look("threads.untrash:");
    eprintln!("+TRASH: {:?}", api.put("messages/batchModify", &serde_json::json!({ "ids": [d.msg], "addLabelIds": ["TRASH"] })).map(|_| ()));
    look("batchModify +TRASH:");
    // written on although it's in the trash (the window was still open on another device)
    let again = api.save_draft(Some(&d.id), raw.replace("never sent", "written on").as_bytes(), Some(&d.thread), &|_| {});
    eprintln!("saved again: {:?}", again.as_ref().map(|r| (r.id == d.id, r.msg == d.msg, r.thread == d.thread)));
    let e = again.unwrap_or(d.clone());
    eprintln!("its labels: {:?}", api.draft_labels(&e.id));
    eprintln!("deleted: {:?}", api.delete_draft(&e.id));
    eprintln!("after it: {:?}, {:?}", api.draft_labels(&e.id), api.ask(&format!("threads/{}?format=minimal", e.thread)).map(|_| "still there"));
}

/// Saves a draft of its own a few times, with and without naming its conversation, and with
/// another subject: which conversation is it in then?
#[test]
#[ignore]
fn what_saving_again_does() {
    let Ok(email) = std::env::var("GM_LIVE") else { return };
    crate::config::follow_env();
    let api = Api::new(crate::config::load_client().expect("client"), crate::auth::stored_refresh_token(&email).expect("signed in"));
    let raw = |subject: &str, text: &str| format!("From: {email}\r\nTo: {email}\r\nSubject: {subject}\r\nContent-Type: text/plain\r\n\r\n{text}").into_bytes();
    let d = api.save_draft(None, &raw("gmail-rs test: again", "one"), None, &|_| {}).unwrap();
    let mut last = d.clone();
    for (what, subject, thread) in [("no conversation named", "gmail-rs test: again", false), ("named", "gmail-rs test: again", true), ("no conversation, new subject", "gmail-rs test: other", false), ("named, new subject", "gmail-rs test: third", true)] {
        let e = api.save_draft(Some(&d.id), &raw(subject, what), thread.then_some(last.thread.as_str()), &|_| {});
        eprintln!("{what:<30} {:?}", e.as_ref().map(|e| (e.id == d.id, format!("same message {}", e.msg == last.msg), format!("same conversation {}", e.thread == last.thread), format!("the first {}", e.thread == d.thread))));
        if let Ok(e) = e {
            last = e;
        }
    }
    eprintln!("deleted: {:?}", api.delete_draft(&d.id));
}

/// How many conversations All Mail has, by listing them, and by what Gmail says about the mailbox.
/// (Reads only.)
#[test]
#[ignore]
fn how_many_there_are() {
    if std::env::var("GM_LIVE").is_err() {
        return;
    }
    crate::config::follow_env();
    let client = crate::config::load_client().expect("client");
    for (i, a) in crate::config::Settings::load().accounts.iter().enumerate() {
        let Some(token) = crate::auth::stored_refresh_token(&a.email) else { continue };
        let api = Api::new(client.clone(), token);
        let said = api.counts(&[]).map(|c| c.1);
        if said.as_ref().is_ok_and(|n| *n > 12_000) {
            eprintln!("{i}: {said:?} (too many to list them)");
            continue;
        }
        eprintln!("{i}: {said:?}, listed {:?}", api.all_thread_ids(&[], "").map(|v| v.len()));
    }
}

/// How many addresses each account can send from, and what Gmail knows of their names and
/// signatures: only how long they are, nothing of what they say. (Reads only.)
#[test]
#[ignore]
fn what_they_send_as() {
    if std::env::var("GM_LIVE").is_err() {
        return;
    }
    crate::config::follow_env();
    let client = crate::config::load_client().expect("client");
    for (i, a) in crate::config::Settings::load().accounts.iter().enumerate() {
        let Some(token) = crate::auth::stored_refresh_token(&a.email) else { continue };
        let api = Api::new(client.clone(), token);
        let v = match api.ask("settings/sendAs") {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{i}: {e}");
                continue;
            }
        };
        for s in v["sendAs"].as_array().into_iter().flatten() {
            let t = |k: &str| s[k].as_str().unwrap_or("");
            let sig = t("signature");
            let tags: std::collections::BTreeSet<&str> = sig.split('<').skip(1).filter_map(|x| x.split([' ', '>', '/']).next()).filter(|x| !x.is_empty()).collect();
            eprintln!("{i}: own address {}, primary {}, default {}, alias {}, verified {:?}, name {} characters (the app's: {}, the same: {}), reply-to {}, signature {} characters {tags:?}, own server {}, keys {:?}", t("sendAsEmail").eq_ignore_ascii_case(&a.email), s["isPrimary"], s["isDefault"], s["treatAsAlias"], t("verificationStatus"), t("displayName").chars().count(), a.name.chars().count(), t("displayName") == a.name, !t("replyToAddress").is_empty(), sig.chars().count(), s["smtpMsa"].is_object(), s.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
        }
    }
}

/// Puts mails that tests left behind in the trash: `GM_TIDY=<conversation>,…`. Only what's named
/// "gmail-rs test…".
#[test]
#[ignore]
fn tidy_up() {
    let (Ok(email), Ok(ids)) = (std::env::var("GM_LIVE"), std::env::var("GM_TIDY")) else { return };
    crate::config::follow_env();
    let api = Api::new(crate::config::load_client().expect("client"), crate::auth::stored_refresh_token(&email).expect("signed in"));
    for id in ids.split(',') {
        let v = match api.ask(&format!("threads/{id}?format=metadata&metadataHeaders=Subject")) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{id}: {e}");
                continue;
            }
        };
        let subjects: Vec<String> = v["messages"].as_array().into_iter().flatten().flat_map(|m| m["payload"]["headers"].as_array().cloned().unwrap_or_default()).filter_map(|h| h["value"].as_str().map(String::from)).collect();
        if subjects.is_empty() || !subjects.iter().all(|s| s.trim_start_matches("Re: ").starts_with("gmail-rs test")) {
            eprintln!("{id}: not a test mail, left alone ({} messages)", subjects.len());
            continue;
        }
        eprintln!("{id}: {subjects:?} -> trash: {:?}", api.trash_threads(&[id.to_string()], false));
    }
}

/// How Gmail's quota comes back once it's used up: bit by bit, or all of it after a minute (see
/// `Api::spend`). Reads one conversation over and over; the account is of no use meanwhile.
/// `GM_QUOTA_THREAD=<its id>`
#[test]
#[ignore]
fn how_the_quota_comes_back() {
    let (Ok(email), Ok(thread)) = (std::env::var("GM_LIVE"), std::env::var("GM_QUOTA_THREAD")) else { return };
    crate::config::follow_env();
    let api = Api::new(crate::config::load_client().expect("client"), crate::auth::stored_refresh_token(&email).expect("signed in"));
    let auth = format!("Bearer {}", api.token().unwrap());
    let ask = |path: &str| -> (u16, String) {
        let mut r = crate::auth::agent().get(format!("https://gmail.googleapis.com/gmail/v1/users/me/{path}")).header("Authorization", &auth).call().expect("network");
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (r.status().as_u16(), text)
    };
    let full = format!("threads/{thread}?format=full");
    let clock = || chrono::Local::now().format("%H:%M:%S%.3f").to_string();
    let small = format!("threads/{thread}?format=minimal");
    // everything there is, as fast as it goes (120 units each)
    let burn = |until: usize| {
        let count = std::sync::atomic::AtomicUsize::new(0);
        eprintln!("{} everything at once", clock());
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| while count.load(std::sync::atomic::Ordering::SeqCst) < until && ask(&full).0 == 200 {
                    count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                });
            }
        });
        eprintln!("{} used {} units", clock(), 120 * count.load(std::sync::atomic::Ordering::SeqCst));
    };
    // then one of 40 units every half second, until they come back
    let come_back = || {
        let t = Instant::now();
        let mut line = String::new();
        let mut row = 0;
        while row < 6 && t.elapsed().as_secs() < 90 {
            let ok = ask(&small).0 == 200;
            row = if ok { row + 1 } else { 0 };
            line += if ok { "+" } else { "." };
            wait(0.5);
        }
        eprintln!("{} back after {:.1} s: {line}", clock(), t.elapsed().as_secs_f64());
    };
    for _ in 0..2 {
        burn(1000);
        come_back();
    }
    // ... and used up slowly: 24 of 120 units in 12 s, over and over, up to the first refusal
    wait(61.0);
    let (t, mut n) = (Instant::now(), 0);
    while t.elapsed().as_secs() < 150 && ask(&full).0 == 200 {
        n += 1;
        wait(0.35);
    }
    eprintln!("{} slowly: {} units in {:.0} s", clock(), n * 120, t.elapsed().as_secs_f64());
    come_back();
}

fn bytes(n: u32) -> Vec<u8> {
    (0..n).map(|i| (i.wrapping_mul(7919) >> 3) as u8).collect()
}

/// Everything about sending, one after the other.
#[test]
#[ignore]
fn writing_and_sending() {
    let Some(mut l) = setup() else { return };
    assert!(l.w.until(30.0, |a| a.list().is_some_and(|x| x.loaded)), "the list is there: {:?}", l.w.toast());
    let text = "שלום\r\nnotes\r\n".as_bytes().to_vec();
    let bin = bytes(300_000);
    let files = l.dir.join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("הערות, 1.txt"), &text).unwrap();
    std::fs::write(files.join("data.bin"), &bin).unwrap();
    let paths = || vec![files.join("הערות, 1.txt"), files.join("data.bin")];
    let same = |l: &Live, m: &Message| {
        for (name, data) in [("הערות, 1.txt", &text), ("data.bin", &bin)] {
            let a = m.attachments.iter().find(|a| a.filename == name).unwrap_or_else(|| panic!("{name} is missing: {:?}", m.attachments.iter().map(|a| &a.filename).collect::<Vec<_>>()));
            let got = a.data.clone().map_or_else(|| l.api.attachment(&m.id, &a.id), Ok).expect("attachment");
            assert!(got == *data, "{name} isn't the same");
        }
    };

    // (`GM_LIVE_ONLY=1,4`: only these; the first one is needed for most of the others)
    let only = std::env::var("GM_LIVE_ONLY").unwrap_or_default();
    let on = |n: &str| only.is_empty() || only.split(',').any(|x| x == n);
    let email = l.info.email.clone();

    // 1. by keyboard, with formatting, Hebrew, a list and files
    let first = if ["1", "3", "6", "8"].into_iter().any(on) {
    let id = l.new_message("everything");
    l.w.key("ctrl+B");
    l.w.write("Bold");
    l.w.key("ctrl+B");
    l.w.write(" and plain.\nשלום, זו שורה בעברית עם English.\n");
    l.w.key("ctrl+shift+Num8");
    l.w.write("milk\neggs");
    l.w.app.attach(id, paths(), false);
    assert!(l.w.until(10.0, |a| a.composes.iter().any(|c| c.id == id && c.files.len() == 2 && c.ui.loading == 0)));
    l.w.shot("live-1-written");
    let clicked = Instant::now();
    let sent = l.send();
    assert!(clicked.elapsed().as_secs_f64() > 4.9, "Undo is offered for 5 seconds");
    let m = l.one("everything");
    assert_eq!(m.id, sent);
    let html = m.html.clone().unwrap();
    eprintln!("  html: {html}");
    assert!(html.contains("<b>Bold</b> and plain.") && html.contains("<li") && html.contains("milk") && html.contains("rtl"));
    assert!(m.text.as_ref().unwrap().contains("Bold and plain."), "{:?}", m.text);
    assert_eq!(m.from.email, l.info.email);
    same(&l, &m);
    assert!(l.on_disk().is_empty() && l.w.app.composes.is_empty());
    eprintln!("1 OK: written by keyboard, sent once, looks and files intact");
    m
    } else {
        Message::default()
    };

    // 2. "Undo", changed, sent again
    if on("2") {
    let id = l.new_message("second thoughts");
    l.w.write("too early");
    l.w.key("ctrl+Enter");
    l.w.run(2.0);
    assert!(l.w.toast().starts_with("Message sent") || l.w.toast().starts_with("Sending"), "{:?}", l.w.toast());
    l.w.press('z');
    assert!(l.w.app.sends.iter().all(|s| s.c.id != id), "taken back");
    let c = l.msg(id);
    assert_eq!((c.body.as_str(), c.to.list.len(), c.out.is_none()), ("too early", 1, true));
    l.w.run(7.0);
    assert!(l.there(SENT, "second thoughts").is_empty(), "it went out all the same");
    l.w.write(", and more");
    assert_eq!(l.msg(id).body, "too early, and more", "the cursor is back at the end of the text");
    l.send();
    let m = l.one("second thoughts");
    assert!(m.text.unwrap().contains("too early, and more"));
    assert!(l.on_disk().is_empty());
    eprintln!("2 OK: taken back, nothing went out, sent once after that");
    }

    // 3. a reply in the conversation, saved as a draft on the way
    if on("3") {
    l.open(&first.thread_id);
    l.w.press('r');
    l.w.run(0.5);
    let id = l.w.app.composes.last().expect("r opens a reply").id;
    assert!(l.msg(id).inline);
    l.w.write("a reply\nin two lines");
    assert!(l.w.until(30.0, |a| a.composes.iter().any(|c| c.id == id && c.saved_note == "Draft saved")), "{}", l.msg(id).saved_note);
    l.w.shot("live-3-reply");
    let drafts = l.there(DRAFT, "everything");
    assert_eq!((drafts.len(), drafts[0].thread_id == first.thread_id), (1, true));
    l.w.run(12.0); // (the window looks for news meanwhile: the draft must not show up twice)
    assert_eq!(l.w.app.composes.len(), 1);
    assert_eq!(l.w.app.shown_messages().len(), 1);
    let sent = l.send();
    assert_eq!(l.w.app.shown_messages().len(), 2, "at once in the conversation, once");
    l.w.run(15.0);
    l.w.shot("live-3-sent");
    let shown = l.w.app.shown_messages();
    assert_eq!((shown.len(), &shown[1]), (2, &sent), "and then it's Gmail's own");
    let t = l.api.thread(&first.thread_id).unwrap();
    assert_eq!(t.messages.len(), 2);
    let r = &t.messages[1];
    assert_eq!((r.in_reply_to.as_str(), r.subject.as_str()), (first.message_id.as_str(), format!("Re: {}", first.subject).as_str()));
    assert!(r.references.contains(&first.message_id) && r.html.as_ref().unwrap().contains("gmail_quote"));
    assert!(l.on_disk().is_empty() && l.there(DRAFT, "everything").is_empty());
    l.w.app.acts.push(Act::CloseThread);
    eprintln!("3 OK: replied in the conversation, one draft on the way, none left");
    }

    // 4. a draft: closed, opened again from Drafts, changed, discarded
    if on("4") {
    let id = l.new_message("draft");
    l.w.key("ctrl+I");
    l.w.write("first");
    l.w.key("ctrl+I");
    l.w.write(" version");
    l.w.app.attach(id, vec![files.join("data.bin")], false);
    assert!(l.w.until(10.0, |a| a.composes.iter().any(|c| c.id == id && c.files.len() == 1)));
    l.w.key("Escape");
    assert!(l.w.until(60.0, |a| a.composes.is_empty()), "Esc saves and closes it");
    eprintln!("  it says {:?}", l.w.toast());
    assert!(l.on_disk().is_empty());
    l.w.app.acts.push(Act::Go(crate::mail::Folder::Label(DRAFT.into())));
    l.w.run(0.1);
    let subject = l.subject("draft");
    assert!(l.w.until(30.0, |a| a.list().is_some_and(|x| x.loaded && x.threads.iter().any(|t| t.subject == subject))), "it's in Drafts");
    let row = l.w.app.list().unwrap().threads.iter().find(|t| t.subject == subject).unwrap().id.clone();
    l.w.run(0.5);
    l.w.shot("live-4-drafts");
    l.w.app.acts.push(Act::EditDraft(row));
    let open = l.w.until(30.0, |a| a.composes.len() == 1 && !a.composes[0].waiting());
    let a = &l.w.app;
    let files: Vec<_> = a.composes.iter().flat_map(|c| c.files.iter()).map(|f| (f.size, f.data.len(), f.from.is_some())).collect();
    assert!(open, "it opens again: {} open, files {files:?}, {:?}, {:?}, open {:?}, {:?}", a.composes.len(), l.w.toast(), a.thread_error, a.open, a.accts[0].error);
    let c = &l.w.app.composes[0];
    assert_eq!((c.body.as_str(), c.inline), ("first version", false));
    assert!(c.rich.style_at(&c.body, 2) & ITALIC != 0 && c.rich.style_at(&c.body, 8) & (ITALIC | BOLD) == 0);
    assert!(c.files.len() == 1 && *c.files[0].data == bin);
    let id = c.id;
    l.w.run(0.5);
    l.w.key("ctrl+End");
    l.w.write(" two");
    assert!(l.w.until(30.0, |a| a.composes[0].saved_note == "Draft saved"), "{}", l.msg(id).saved_note);
    let d = l.there(DRAFT, "draft");
    assert_eq!(d.len(), 1, "it's still one draft");
    assert!(d[0].text.as_ref().unwrap().contains("first version two"), "{:?}", d[0].text);
    assert_eq!(d[0].attachments[0].size, bin.len() as u64);
    l.w.key("ctrl+shift+D");
    assert!(l.w.app.composes.is_empty() && l.w.toast() == "Draft discarded", "{:?}", l.w.toast());
    l.w.settle();
    assert!(l.there(DRAFT, "draft").is_empty() && l.on_disk().is_empty());
    eprintln!("4 OK: draft closed, opened again with looks and file, changed, discarded");
    }

    // 5. offline: kept, said so, sent when the connection is back
    if on("5") {
    l.w.app.acts.push(Act::Go(crate::mail::Folder::All));
    l.w.run(0.5);
    let id = l.new_message("offline");
    l.w.write("written on the train");
    let real = l.w.app.accts[0].api.replace(Api::on("http://127.0.0.1:1", Duration::from_secs(60)));
    l.w.app.share_apis();
    l.w.key("ctrl+Enter");
    assert!(l.w.until(60.0, |a| a.sends.iter().any(|s| s.c.id == id && s.waits())), "it waits");
    l.w.run(0.3);
    l.w.shot("live-5-offline");
    eprintln!("  it says {:?}", l.w.toast());
    assert!(l.w.toast().contains("offline"));
    assert_eq!(l.on_disk().len(), 1);
    assert!(l.there(SENT, "offline").is_empty());
    l.w.app.accts[0].api = real;
    l.w.app.share_apis();
    l.w.app.try_again(&email);
    l.sent();
    assert!(l.one("offline").text.unwrap().contains("written on the train"));
    assert!(l.on_disk().is_empty());
    eprintln!("5 OK: sent once when the connection was back");
    }

    // 6. a forward sent at once, its files not downloaded yet
    if on("6") {
    l.open(&first.thread_id);
    l.w.app.acts.push(Act::Reply(first.id.clone(), Kind::Forward));
    l.w.run(0.2);
    let c = l.w.app.composes.last_mut().unwrap();
    assert_eq!(c.files.iter().filter(|f| f.is_file()).count(), 2);
    c.subject = format!("{}: forwarded", l.tag);
    l.w.write(&email);
    l.w.key("Enter");
    l.send();
    let m = l.one("forwarded");
    same(&l, &m);
    assert!(m.html.unwrap().contains("Forwarded message"));
    l.w.app.acts.push(Act::CloseThread);
    eprintln!("6 OK: forwarded with both files");
    }

    // 7. scheduled, and sent by the notifier's code when it's time
    if on("7") {
    let id = l.new_message("later");
    l.w.write("not now");
    let at = chrono::Utc::now().timestamp() + 20;
    l.w.app.acts.push(Act::Schedule { compose: id, at });
    assert!(l.w.until(30.0, |a| a.local.scheduled.len() == 1), "{:?}", l.w.toast());
    eprintln!("  it says {:?}", l.w.toast());
    assert!(outbox_due(&l).is_empty(), "too early");
    assert!(l.there(SENT, "later").is_empty());
    while chrono::Utc::now().timestamp() < at {
        wait(0.5);
    }
    assert_eq!(outbox_due(&l).len(), 1);
    assert!(l.one("later").text.unwrap().contains("not now"));
    assert!(crate::local::load().scheduled.is_empty() && l.on_disk().is_empty());
    eprintln!("7 OK: scheduled mail went out once, on time");
    }

    // 8. a file that isn't there any more: not sent without it, and open again
    if on("8") {
    let id = l.new_message("must not arrive");
    l.w.write("with a file");
    let c = l.w.app.composes.iter_mut().find(|c| c.id == id).unwrap();
    c.files.push(Part { from: Some((first.id.clone(), "no-such-attachment".into())), size: 10, ..Part::new("gone.pdf", "application/pdf", vec![]) });
    l.w.key("ctrl+Enter");
    assert!(l.w.until(60.0, |a| a.composes.iter().any(|c| c.id == id)), "{:?}", l.w.toast());
    l.w.run(0.3);
    l.w.shot("live-8-refused");
    assert!(matches!(&l.w.app.popup, Some(Popup::Error { text, .. }) if text.contains("gone.pdf")));
    l.w.app.popup = None;
    wait(2.0);
    assert!(l.there(SENT, "must not arrive").is_empty());
    l.w.run(0.2);
    l.w.app.discard(id);
    l.w.settle();
    assert!(l.on_disk().is_empty() && l.there(DRAFT, "must not arrive").is_empty());
    eprintln!("8 OK: refused with the reason, message open again");
    }

    // 9. the window is closed right after typing, and right after "Send"
    if on("9") {
    l.new_message("closing one");
    l.w.write("last words");
    let c = l.new_message("closing two");
    l.w.write("sent and closed");
    l.w.app.try_send(c, false);
    let t = Instant::now();
    l.w.app.on_exit();
    eprintln!("  closing took {:.1} s", t.elapsed().as_secs_f64());
    assert!(l.one("closing two").text.unwrap().contains("sent and closed"));
    let d = l.there(DRAFT, "closing one");
    assert_eq!(d.len(), 1);
    assert!(d[0].text.as_ref().unwrap().contains("last words"));
    let keys = Store::new(false).keys();
    assert!(keys.is_empty(), "{keys:?}");
    l.api.delete_draft(&l.api.draft_for_message(&d[0].id).unwrap().unwrap()).unwrap();
    eprintln!("9 OK: closed right after typing (saved) and right after Send (sent)");
    }

    // 10. left on disk by a window that's gone (the PC went off): the notifier sends it
    if on("10") {
    let mut c = Compose::new(1, &l.info, "");
    c.to = vec![Address { name: String::new(), email: l.info.email.clone() }].into();
    c.subject = l.subject("left behind");
    c.body = "from the notifier".into();
    c.out = Some(Out::now(0));
    let store = Store::new(false);
    store.save(&c).done().unwrap();
    assert_eq!(outbox::waiting(&store), [l.info.email.clone()]);
    assert_eq!(outbox::visit(&store, &l.info.email, &l.api, true).len(), 1);
    assert!(l.one("left behind").text.unwrap().contains("from the notifier"));
    assert!(store.keys().is_empty());
    eprintln!("10 OK: the notifier sends what the window left behind");
    }
}

/// What the notifier does every few seconds.
fn outbox_due(l: &Live) -> Vec<crate::local::Done> {
    crate::local::run_due(&l.api, &l.info.email, &crate::local::load())
}

/// How a message is built, without what's in it: its parts, one per line.
fn parts(v: &serde_json::Value, depth: usize, out: &mut Vec<String>) {
    let mime = v["mimeType"].as_str().unwrap_or("");
    let named = v["filename"].as_str().is_some_and(|f| !f.is_empty());
    let method = v["headers"].as_array().into_iter().flatten().filter(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("content-type"))).filter_map(|h| h["value"].as_str()).map(|t| crate::mime::param(t, "method")).collect::<String>();
    let how = if v["body"]["data"].is_string() { "inline" } else if v["body"]["attachmentId"].is_string() { "by id" } else { "" };
    out.push(format!("{}{mime}{}{}{}", "-".repeat(depth), if named { " named" } else { "" }, if method.is_empty() { String::new() } else { format!(" method={method}") }, if how.is_empty() { String::new() } else { format!(" ({how}, {})", v["body"]["size"]) }));
    for p in v["parts"].as_array().into_iter().flatten() {
        parts(p, depth + 1, out);
    }
}

/// Mails with other mails attached (looks only; prints how they're built).
#[test]
#[ignore]
fn attached_mails() {
    if std::env::var("GM_LIVE").is_err() {
        return;
    }
    crate::config::follow_env();
    let client = crate::config::load_client().expect("client");
    for (n, a) in Settings::load().accounts.iter().enumerate() {
        let Some(t) = crate::auth::stored_refresh_token(&a.email) else { continue };
        let api = Api::new(client.clone(), t);
        for q in ["filename%3Aeml", "from%3Amailer-daemon"] {
            let list = match api.ask(&format!("messages?maxResults=3&q={q}")) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("account {n}: {e}");
                    break;
                }
            };
            for id in list["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()) {
                let Ok(v) = api.ask(&format!("messages/{id}?format=full")) else { continue };
                let mut how = vec![];
                parts(&v["payload"], 0, &mut how);
                eprintln!("account {n}, {q}:\n  {}", how.join("\n  "));
            }
        }
    }
}

/// What real invitations look like, and whether they can be read (looks only; prints how they're
/// built, nothing of what's in them).
#[test]
#[ignore]
fn invitations() {
    if std::env::var("GM_LIVE").is_err() {
        return;
    }
    crate::config::follow_env();
    let client = crate::config::load_client().expect("client");
    for (n, a) in Settings::load().accounts.iter().enumerate() {
        let Some(t) = crate::auth::stored_refresh_token(&a.email) else { continue };
        let api = Api::new(client.clone(), t);
        let scopes = api.token().map(|t| crate::auth::scopes(&t)).unwrap_or_default();
        let list = match api.ask("messages?maxResults=6&q=filename%3Aics") {
            Ok(l) => l,
            Err(e) => {
                eprintln!("account {n}: {e}");
                continue;
            }
        };
        let threads = api.ask("threads?maxResults=100&q=filename%3Aics").map(|v| v["threads"].as_array().map_or(0, Vec::len)).unwrap_or(0);
        let ids: Vec<&str> = list["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).collect();
        eprintln!("account {n}: {threads} conversations with .ics; calendar allowed: {}", scopes.contains("calendar"));
        for id in ids {
            let Ok(v) = api.ask(&format!("messages/{id}?format=full")) else { continue };
            let mut how = vec![];
            parts(&v["payload"], 0, &mut how);
            eprintln!("  {}", how.join(" | "));
            let m = crate::mime::message(&v);
            for a in m.attachments.iter().filter(|a| a.mime.contains("calendar") || a.mime.contains("ics") || a.filename.to_lowercase().ends_with(".ics")) {
                let bytes = a.data.clone().map(Ok).unwrap_or_else(|| api.attachment(&m.id, &a.id));
                let Ok(b) = bytes else { continue };
                let text = String::from_utf8_lossy(&crate::ics::unfold(&b)).into_owned();
                let zones: std::collections::BTreeSet<&str> = text.lines().filter(|l| l.starts_with("DT") || l.starts_with("RECURRENCE")).filter_map(|l| l.split_once("TZID=")).map(|l| l.1.split([':', ';']).next().unwrap_or("")).collect();
                let events = text.lines().filter(|l| l.trim() == "BEGIN:VEVENT").count();
                match crate::ics::parse(&text) {
                    Some(e) => eprintln!("    {:?}: {events} event(s), {} guests, organizer {}, zone {:?} (named {zones:?}), place {}, link {}, repeat {:?}, one occurrence {}, text {}, answered already {}", e.kind, e.guests.len(), e.organizer.is_some(), e.zone, if e.place.is_empty() { "none" } else if crate::ics::is_link(&e.place) { "a link" } else { "words" }, e.link.as_ref().map_or("none".into(), |l| l.split('/').nth(2).unwrap_or("").to_string()), e.repeat(), e.occurrence.is_some(), e.text.len(), e.guests.iter().any(|g| g.who.is(&api_me(&api)) && g.answer != "NEEDS-ACTION")),
                    None => eprintln!("    NOT READ: {} bytes, {events} event(s), {:?}", b.len(), text.lines().take(3).map(|l| l.split([':', ';']).next().unwrap_or("")).collect::<Vec<_>>()),
                }
            }
        }
    }
}

fn api_me(api: &Api) -> String {
    api.profile().map(|p| p.0).unwrap_or_default()
}
