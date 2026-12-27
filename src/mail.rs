//! Accounts and their mail as the window sees it, plus the plumbing that runs Gmail requests
//! on background threads and hands the answers back to the UI.

use crate::api::Api;
use crate::config::AccountInfo;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};

/// What the list shows.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Folder {
    /// The inbox (its Primary tab when inbox tabs are on).
    Inbox,
    /// Another inbox tab: a CATEGORY_* label.
    Tab(String),
    /// Any label: Starred, Sent, Drafts, Spam, Trash, a category from the left column, or the
    /// user's own labels.
    Label(String),
    All,
    Search(String),
    /// Every account's inbox in one list, or (with text) a search in every account.
    Unified(String),
}

impl Folder {
    /// (labelIds, q) for threads.list
    pub fn query(&self, tabs: bool) -> (Vec<String>, String) {
        match self {
            // Gmail has these as searches, not labels (and adds what's snoozed or scheduled here)
            Folder::Label(l) if l == SNOOZED => (vec![], "in:snoozed".into()),
            Folder::Label(l) if l == SCHEDULED => (vec![], "in:scheduled".into()),
            // (what has no tab of its own is in Primary: forums, and mail without a category)
            Folder::Inbox if tabs => (vec![INBOX.into()], "-category:promotions -category:social -category:updates".into()),
            Folder::Inbox => (vec![INBOX.into()], String::new()),
            Folder::Tab(c) => (vec![INBOX.into(), c.clone()], String::new()),
            Folder::Label(l) => (vec![l.clone()], String::new()),
            Folder::All => (vec![], String::new()),
            Folder::Search(q) => (vec![], q.clone()),
            Folder::Unified(q) if q.is_empty() => (vec![INBOX.into()], String::new()),
            Folder::Unified(q) => (vec![], q.clone()),
        }
    }

    pub fn title(&self, labels: &[Label]) -> String {
        match self {
            Folder::Inbox | Folder::Tab(_) => "Inbox".into(),
            Folder::All => "All Mail".into(),
            Folder::Search(q) => format!("Search results for \"{q}\""),
            Folder::Unified(q) if q.is_empty() => "All inboxes".into(),
            Folder::Unified(q) => format!("Search results for \"{q}\" in all accounts"),
            Folder::Label(id) => system_name(id).map(String::from).unwrap_or_else(|| labels.iter().find(|l| l.id == *id).map(|l| l.name.clone()).unwrap_or_else(|| id.clone())),
        }
    }

    /// The label a conversation leaves when it's archived or moved from here.
    pub fn home_label(&self) -> Option<&str> {
        match self {
            Folder::Inbox | Folder::Tab(_) => Some(INBOX),
            Folder::Unified(q) if q.is_empty() => Some(INBOX),
            Folder::Label(l) if l != STARRED && l != IMPORTANT && l != SENT && l != DRAFT && !l.starts_with("CATEGORY_") && l != SCHEDULED && l != SNOOZED => Some(l),
            _ => None,
        }
    }

    pub fn is_inbox(&self) -> bool {
        matches!(self, Folder::Inbox | Folder::Tab(_))
    }

    pub fn is_unified(&self) -> bool {
        matches!(self, Folder::Unified(_))
    }

    /// The text searched for, if this is a search.
    pub fn searched(&self) -> Option<&str> {
        match self {
            Folder::Search(q) => Some(q),
            Folder::Unified(q) if !q.is_empty() => Some(q),
            _ => None,
        }
    }

    pub fn is_trash_or_spam(&self) -> bool {
        matches!(self, Folder::Label(l) if l == TRASH || l == SPAM)
    }
}

#[derive(Default, Clone)]
pub struct List {
    pub threads: Vec<ThreadSummary>,
    pub page: usize,
    /// page token of each page loaded so far (page 0 has none)
    pub tokens: Vec<Option<String>>,
    pub next: Option<String>,
    pub est: u32,
    pub loading: bool,
    pub seq: u64,
    pub loaded: bool,
    pub error: Option<String>,
    /// the page asked for last, and when
    pub asked: (usize, f64),
    /// the rows on screen stay until all the new ones are there
    pub quiet: bool,
    /// once more after this time: something happened while it was being loaded
    pub again: bool,
    /// (the combined inbox) the rows are from the last time the app ran
    pub past: bool,
}

/// Messages (each with its conversation), and what they had and lacked (`Account::exceptions`).
pub struct Exception {
    pub messages: Vec<(String, String)>,
    pub had: Vec<String>,
    pub lacked: Vec<String>,
}

#[derive(Default)]
pub struct Account {
    pub info: AccountInfo,
    pub api: Option<Api>,
    pub labels: Vec<Label>,
    pub history: u64,
    pub lists: HashMap<Folder, List>,
    pub threads: HashMap<String, Thread>,
    pub thread_order: Vec<String>,
    pub error: Option<String>,
    /// something couldn't be loaded for the moment: how often in a row, and when (app time) it's
    /// asked for again (0: nothing is missing)
    pub fails: u32,
    pub again_at: f64,
    /// inbox tab -> (unread count, a few senders)
    pub tabs: HashMap<String, (u32, Vec<String>)>,
    /// inbox tab -> its unread count when last looked at ("N new" counts from there)
    pub tabs_seen: HashMap<String, u32>,
    pub last_poll: f64,
    pub polling: bool,
    /// when to look for changes next, besides the usual times
    pub looks: Vec<f64>,
    /// when all labels were loaded last
    pub labels_at: f64,
    pub unread: u32,
    /// how many conversations All Mail has (0: not known yet)
    pub all_mail: u32,
    /// the drafts of what's being written or sent here that are in Gmail's number of drafts
    pub counted: Vec<crate::outbox::Slot>,
    /// its vacation responder, if that's on, and when it was last looked at (app time)
    pub away: Option<serde_json::Value>,
    pub away_at: f64,
    /// the address book: everyone seen in this account's mail (for the To box)
    pub contacts: Vec<Address>,
    /// the people this account writes to were looked up (once; see `App::learn_contacts`)
    pub contacts_asked: bool,
    /// how often it wrote to each address, and when last (unix ms): the first ones to suggest
    pub written: HashMap<String, (u32, i64)>,
    /// the files in its mail
    pub clips: crate::clips::Clips,
    /// messages that came in a moment ago, and weren't looked at for a blocked sender yet
    pub arrived: Vec<String>,
    /// when the name and profile picture were last fetched (app time; 0 = not yet)
    pub profile_checked: f64,
}

impl Account {
    /// Nothing can be asked for until the user has signed in to it again.
    pub fn signed_out(&self) -> bool {
        self.api.is_none() || self.error.as_deref().is_some_and(crate::outbox::signed_out)
    }

    pub fn label(&self, id: &str) -> Option<&Label> {
        self.labels.iter().find(|l| l.id == id)
    }

    pub fn label_unread(&self, id: &str) -> u32 {
        self.label(id).map_or(0, |l| l.threads_unread)
    }

    /// Adds people to the address book.
    pub fn learn<'a>(&mut self, people: impl Iterator<Item = &'a Address>) {
        for a in people {
            if !a.email.contains('@') || a.email.eq_ignore_ascii_case(&self.info.email) {
                continue;
            }
            match self.contacts.iter_mut().find(|c| c.email.eq_ignore_ascii_case(&a.email)) {
                Some(c) if c.name.is_empty() => c.name = a.name.clone(),
                Some(_) => {}
                None => self.contacts.push(a.clone()),
            }
        }
    }

    /// Someone was written to at `t` (unix ms).
    pub fn wrote<'a>(&mut self, people: impl Iterator<Item = &'a Address> + Clone, t: i64) {
        self.learn(people.clone());
        for a in people.filter(|a| a.valid()) {
            let w = self.written.entry(a.email.to_lowercase()).or_default();
            *w = (w.0 + 1, w.1.max(t));
        }
    }

    /// ... and everyone in a list of conversations.
    pub fn learn_from_list(&mut self, threads: &[ThreadSummary]) {
        for m in threads.iter().flat_map(|t| t.messages.iter()) {
            self.learn(std::iter::once(&Address { name: m.from_name.clone(), email: m.from_email.clone() }));
            self.learn(crate::mime::parse_addresses(&m.to).iter());
        }
    }

    pub fn cache_thread(&mut self, t: Thread) {
        for m in &t.messages {
            self.learn(std::iter::once(&m.from).chain(m.to.iter()).chain(m.cc.iter()));
            self.clips.learn(&m.id, crate::clips::files_of(m));
        }
        self.thread_order.retain(|x| *x != t.id);
        self.thread_order.push(t.id.clone());
        self.threads.insert(t.id.clone(), t);
        while self.thread_order.len() > 40 {
            let old = self.thread_order.remove(0);
            self.threads.remove(&old);
        }
    }

    /// The messages a label change does nothing (or not all of it) to: they have a label already
    /// that the conversation gets, or lack one that it loses. When the change is taken back,
    /// they have to be put right after the whole conversation.
    pub fn exceptions(&self, threads: &[String], add: &[String], remove: &[String]) -> Vec<Exception> {
        let mut out: Vec<Exception> = vec![];
        for id in threads {
            let messages: Vec<(&String, &Vec<String>)> = match (self.row(id), self.threads.get(id)) {
                (_, Some(t)) => t.messages.iter().map(|m| (&m.id, &m.labels)).collect(),
                (Some(r), _) => r.messages.iter().map(|m| (&m.id, &m.labels)).collect(),
                _ => continue,
            };
            for (m, labels) in messages.into_iter().filter(|m| !m.0.starts_with("out:")) {
                let is = |l: &str| labels.iter().any(|x| x == l);
                let had: Vec<String> = add.iter().filter(|l| is(l)).cloned().collect();
                // (whether one's own messages are in the inbox makes no difference)
                let lacked: Vec<String> = remove.iter().filter(|l| !is(l) && !(*l == INBOX && (is(SENT) || is(DRAFT)))).cloned().collect();
                if had.is_empty() && lacked.is_empty() {
                    continue;
                }
                match out.iter_mut().find(|d| d.had == had && d.lacked == lacked) {
                    Some(d) => d.messages.push((m.clone(), id.clone())),
                    None => out.push(Exception { messages: vec![(m.clone(), id.clone())], had, lacked }),
                }
            }
        }
        out
    }

    /// Applies a label change to everything shown, right away (the request follows): to these
    /// messages of the conversations (none given: to all of them), and to the counts in the left
    /// column.
    pub fn apply(&mut self, threads: &[String], msgs: &[String], add: &[String], remove: &[String]) {
        let change = |id: &str, labels: &mut Vec<String>| {
            if !msgs.is_empty() && !msgs.iter().any(|m| m == id) {
                return;
            }
            labels.retain(|l| !remove.contains(l));
            for a in add {
                if !labels.contains(a) {
                    labels.push(a.clone());
                }
            }
        };
        // where a conversation counts ("" is All Mail), and where it counts as unread
        type Counts = (HashSet<String>, HashSet<String>);
        fn counts<'a>(messages: impl Iterator<Item = &'a Vec<String>>) -> Counts {
            let (mut all, mut unread) = Counts::default();
            for l in messages {
                let away = l.iter().any(|x| x == TRASH || x == SPAM);
                let new = l.iter().any(|x| x == UNREAD);
                if !away {
                    all.insert(String::new());
                }
                for x in l.iter().filter(|x| !away || *x == TRASH || *x == SPAM) {
                    all.insert(x.clone());
                    if new {
                        unread.insert(x.clone());
                    }
                }
            }
            (all, unread)
        }
        let ids: HashSet<&String> = threads.iter().collect();
        let mut seen: HashMap<String, (Counts, Counts)> = HashMap::new();
        for t in self.lists.values_mut().flat_map(|l| l.threads.iter_mut()).filter(|t| ids.contains(&t.id)) {
            let was = (!seen.contains_key(&t.id)).then(|| counts(t.messages.iter().map(|m| &m.labels)));
            t.messages.iter_mut().for_each(|m| change(&m.id, &mut m.labels));
            if let Some(w) = was {
                seen.insert(t.id.clone(), (w, counts(t.messages.iter().map(|m| &m.labels))));
            }
        }
        for id in threads {
            let Some(t) = self.threads.get_mut(id) else { continue };
            let was = (!seen.contains_key(id)).then(|| counts(t.messages.iter().map(|m| &m.labels)));
            t.messages.iter_mut().for_each(|m| change(&m.id, &mut m.labels));
            if let Some(w) = was {
                seen.insert(id.clone(), (w, counts(t.messages.iter().map(|m| &m.labels))));
            }
        }
        for l in &mut self.labels {
            let (mut all, mut unread) = (l.threads_total as i64, l.threads_unread as i64);
            for (was, is) in seen.values() {
                all += is.0.contains(&l.id) as i64 - was.0.contains(&l.id) as i64;
                unread += is.1.contains(&l.id) as i64 - was.1.contains(&l.id) as i64;
            }
            (l.threads_total, l.threads_unread) = (all.max(0) as u32, unread.max(0) as u32);
        }
        if self.all_mail > 0 {
            let more: i64 = seen.values().map(|(was, is)| is.0.contains("") as i64 - was.0.contains("") as i64).sum();
            self.all_mail = (self.all_mail as i64 + more).max(0) as u32;
        }
        self.unread = self.label_unread(INBOX);
    }

    /// Whether there's more known of a conversation than its id.
    pub fn knows(&self, thread: &str) -> bool {
        self.threads.contains_key(thread) || self.row(thread).is_some()
    }

    /// Whether a conversation has a label, as far as it's known.
    pub fn has(&self, thread: &str, label: &str) -> bool {
        match self.row(thread) {
            Some(t) => t.has(label),
            None => self.threads.get(thread).is_some_and(|t| t.messages.iter().any(|m| m.has(label))),
        }
    }

    /// Rows that were taken out of a list go back to where they were.
    pub fn bring_back(&mut self, folder: &Folder, rows: Vec<(usize, ThreadSummary)>) {
        let Some(l) = self.lists.get_mut(folder) else { return };
        for (at, row) in rows {
            if !l.threads.iter().any(|t| t.id == row.id) {
                l.threads.insert(at.min(l.threads.len()), row);
                l.est += 1;
            }
        }
    }

    /// Takes conversations out of the lists they no longer belong in.
    pub fn drop_from(&mut self, folder: &Folder, ids: &[String]) {
        if let Some(l) = self.lists.get_mut(folder) {
            let before = l.threads.len();
            l.threads.retain(|t| !ids.contains(&t.id));
            l.est = l.est.saturating_sub((before - l.threads.len()) as u32);
        }
    }
}

pub enum Purpose {
    /// a picture shown in the mail (key for the image cache)
    Inline,
    /// a copy to look at in another app (its name); saving for keeps is in save.rs
    Open(String),
    /// for the attachment viewer
    Look,
}

pub enum Ev {
    /// ... and how many conversations All Mail has
    Labels(String, Result<(Vec<Label>, u32), String>),
    /// some labels with their counts, and that number
    Counts { acct: String, labels: Vec<Label>, all_mail: u32 },
    /// rows of a list; `more`: the others follow
    List { acct: String, folder: Folder, page: usize, seq: u64, more: bool, res: Result<(Vec<ThreadSummary>, Option<String>, u32), String> },
    Thread { acct: String, id: String, res: Result<Thread, String> },
    /// what happened in a mailbox (`expired`: too much to say)
    History { acct: String, res: Result<crate::api::History, String>, expired: bool },
    Unread { acct: String, res: Result<u32, String> },
    Tab { acct: String, tab: String, n: u32, names: Vec<String> },
    /// a change in the mailbox was made, or not (see `App::change`)
    Done { acct: String, what: String, change: u64, res: Result<(), String> },
    /// a message on its way out (its key) is a step further
    Out { key: String, step: crate::outbox::Step },
    /// a message was saved as a draft, or not: `files` are those it fetched for that, `print` is
    /// what was saved (None: it was discarded meanwhile)
    Draft { compose: u64, print: u64, files: Vec<(u64, std::sync::Arc<Vec<u8>>)>, res: Result<Option<crate::api::DraftRef>, String> },
    /// a file a message being written was still waiting for
    Attached { compose: u64, part: u64, res: Result<Vec<u8>, String> },
    /// files picked for a message were read; `inline`: pictures to go into the text
    Files { compose: u64, inline: bool, files: Vec<Result<crate::mime::Part, (String, String)>> },
    /// people this account has written to, and how often and when
    Contacts { acct: String, res: Result<(Vec<Address>, HashMap<String, (u32, i64)>), String> },
    Nothing,
    Bytes { acct: String, key: String, res: Result<Vec<u8>, String>, purpose: Purpose },
    /// a "Save as" or folder window was closed (None: cancelled). `save` is what to save there;
    /// without it, it's the folder for all downloads (Settings).
    Picked { save: Option<Box<crate::save::Save>>, res: Result<Option<std::path::PathBuf>, String> },
    /// downloads are on disk in `folder` (its name), except `failed`: (name, why). `wait` is the
    /// "Downloading…" message to take away.
    Saved { files: Vec<std::path::PathBuf>, failed: Vec<(String, String)>, folder: String, wait: Option<u64> },
    /// something to tell the user
    Note(String),
    SignedIn(Result<(crate::auth::UserInfo, crate::auth::Grant), String>),
    /// the account's current name and profile picture (they can change after sign-in), and the
    /// name others see on its mail
    Profile { acct: String, res: Result<crate::auth::UserInfo, String>, sent: Option<String> },
    /// that name was changed
    SentName { acct: String, name: String, res: Result<(), String> },
    NewLabel { acct: String, res: Result<Label, String>, apply_to: Vec<String> },
    /// every conversation in this folder
    AllIds { acct: String, folder: Folder, res: Result<Vec<String>, String> },
    /// "Mark all as read": the unread messages in the folder (and their conversations), for each
    /// account, and an error, if any
    AllUnread { ids: Vec<(String, Vec<(String, String)>)>, failed: Option<String> },
    /// the one-click unsubscribe request went through (or not: then its page is opened)
    Unsubscribed { who: String, url: String, ok: bool },
    /// a message saved as a draft to be sent later (on failure it comes back to reopen)
    Scheduled { acct: String, res: Result<(Box<crate::local::Scheduled>, Box<crate::compose::Compose>), (String, Box<crate::compose::Compose>)> },
    Filters { acct: String, res: Result<Vec<serde_json::Value>, String> },
    /// `was`: the filter it takes the place of, if any; `but`: what didn't work, though it's there
    FilterMade { acct: String, was: String, res: Result<serde_json::Value, String>, but: Option<String> },
    FilterGone { acct: String, id: String, res: Result<(), String> },
    /// how many conversations a filter that's being made fits (more than that, if so), and the
    /// addresses mail can be forwarded to
    FilterFits { acct: String, q: String, found: Option<(u32, bool)>, forwards: Vec<String> },
    Vacation { acct: String, res: Result<serde_json::Value, String> },
    /// (with what's saved now)
    VacationSaved { acct: String, res: Result<serde_json::Value, String> },
    /// what Google Calendar says about the event in a message
    Agenda { acct: String, msg: String, res: Result<crate::invite::Agenda, String> },
    /// which messages have files (up to the message `to`), and what those are called
    ClipsFound { acct: String, to: String, res: Result<crate::clips::Found, String> },
    ClipNames { acct: String, res: Result<Vec<(String, Vec<crate::clips::Clip>)>, String> },
    /// an invitation was answered (`before`: what was answered until then), or not
    Answered { acct: String, msg: String, answer: crate::ics::Answer, before: Option<crate::ics::Answer>, res: Result<crate::invite::Told, String> },
    EventAdded { acct: String, msg: String, res: Result<(), String> },
    /// for the attachment viewer: a picture (None: it isn't one), a mail, and a PDF and its pages
    Picture { key: String, img: Option<egui::ColorImage>, reel: Option<crate::reel::Reel> },
    MailRead { key: String, m: std::sync::Arc<Message> },
    PdfOpened { key: String, res: Result<crate::pdf::Doc, crate::pdf::Trouble> },
    PdfPage { key: String, page: usize, width: u32, img: Option<egui::ColorImage> },
}

pub struct Hub {
    pub tx: Sender<Ev>,
    pub rx: Receiver<Ev>,
    ctx: egui::Context,
    /// changes to the mailbox still on their way; closing the window waits for them
    pub busy: Count,
    /// everything that's being done, those included
    pub jobs: Count,
}

type Count = std::sync::Arc<std::sync::atomic::AtomicUsize>;

/// One more job as long as it's there (also if it ends badly).
struct Job(Count);

impl Job {
    fn new(n: &Count) -> Job {
        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Job(n.clone())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Hub {
    pub fn new(ctx: &egui::Context) -> Hub {
        let (tx, rx) = channel();
        Hub { tx, rx, ctx: ctx.clone(), busy: Default::default(), jobs: Default::default() }
    }

    /// Runs `f` on its own thread and delivers what it returns.
    pub fn run(&self, f: impl FnOnce() -> Ev + Send + 'static) {
        self.start(vec![Job::new(&self.jobs)], f);
    }

    /// [`Hub::run`] for something that has to finish even if the window is closed right after.
    pub fn must(&self, f: impl FnOnce() -> Ev + Send + 'static) {
        self.start(vec![Job::new(&self.jobs), Job::new(&self.busy)], f);
    }

    fn start(&self, counts: Vec<Job>, f: impl FnOnce() -> Ev + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        // (much for one that reads a mail with hundreds of things in each other)
        std::thread::Builder::new().stack_size(16 << 20).spawn(move || {
            let ev = f();
            let _ = tx.send(ev);
            drop(counts);
            ctx.request_repaint();
        }).expect("a thread");
    }

    pub fn send_now(&self, ev: Ev) {
        let _ = self.tx.send(ev);
        self.ctx.request_repaint();
    }

    /// For a thread that has more than one thing to tell.
    pub fn teller(&self) -> impl Fn(Ev) + Send + 'static {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        move |ev| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        }
    }
}

// ------------------------------------------------------------------ disk cache

#[derive(Serialize, Deserialize, Default)]
struct Cached {
    labels: Vec<Label>,
    inbox: Vec<ThreadSummary>,
    est: u32,
    history: u64,
    /// the rows are as Gmail had them (caches from before 0.4 have local changes in them)
    #[serde(default)]
    exact: bool,
    #[serde(default)]
    contacts: Vec<Address>,
    /// (since 0.4 that also counts how often: `written`)
    #[serde(default, rename = "sent_read")]
    contacts_asked: bool,
    #[serde(default)]
    written: HashMap<String, (u32, i64)>,
    #[serde(default)]
    tabs_seen: HashMap<String, u32>,
    /// `inbox` holds All Mail (with what the combined inbox had besides) rather than the inbox
    /// (caches from before).
    #[serde(default)]
    all_mail: bool,
    /// the combined inbox had more of this account than the rows that are here
    #[serde(default)]
    further: bool,
    /// the files' names in those rows
    #[serde(default)]
    clips: HashMap<String, Vec<crate::clips::Clip>>,
}

fn cache_path(email: &str) -> std::path::PathBuf {
    crate::config::cache_dir().join(format!("{:016x}.json", crate::images::hash(&email.to_lowercase())))
}

/// Where one gets to in an account, by switching to it say, or by Esc from a search.
pub const HOME: Folder = Folder::All;

/// The labels and the first page (`size` rows) of All Mail and the combined inbox from last time,
/// so the window has something to show at once.
pub fn load_cache(acct: &mut Account, size: usize) {
    let Some(c) = std::fs::read_to_string(cache_path(&acct.info.email)).ok().and_then(|s| serde_json::from_str::<Cached>(&s).ok()) else { return };
    acct.labels = c.labels;
    acct.unread = acct.label_unread(INBOX);
    acct.contacts = c.contacts;
    acct.contacts_asked = c.contacts_asked;
    acct.written = c.written;
    acct.tabs_seen = c.tabs_seen;
    c.clips.into_iter().for_each(|(m, files)| acct.clips.learn(&m, files));
    if !c.all_mail {
        return;
    }
    // what happened since then is in the history
    if let (Some(api), true) = (&acct.api, c.history > 0 && c.exact) {
        acct.history = c.history;
        api.know(&c.inbox);
        api.reached(c.history);
    }
    acct.all_mail = c.est;
    let mut rows = c.inbox;
    rows.sort_by_key(|t| std::cmp::Reverse(t.date()));
    let of = |f: &Folder| rows.iter().filter(|t| crate::sync::belongs(f, false, t)).take(size).cloned().collect();
    let both = Folder::Unified(String::new());
    let inbox = List { threads: of(&both), next: c.further.then(String::new), tokens: vec![None], loaded: true, past: true, ..Default::default() };
    acct.lists.insert(both, inbox);
    acct.lists.insert(HOME, List { threads: of(&HOME), est: c.est, tokens: vec![None], loaded: true, ..Default::default() });
}

pub fn save_cache(acct: &Account, size: usize) {
    let Some(api) = &acct.api else { return };
    let mut inbox = acct.lists.get(&HOME).filter(|l| l.page == 0).map(|l| l.threads.clone()).unwrap_or_default();
    let both = acct.lists.get(&Folder::Unified(String::new()));
    for t in both.into_iter().flat_map(|l| l.threads.iter().take(size)) {
        if !inbox.iter().any(|x| x.id == t.id) {
            inbox.push(t.clone());
        }
    }
    // (the way Gmail has them, without what's only here: a message on its way, a change that may
    // still fail)
    inbox.retain_mut(|t| {
        match api.row(&t.id) {
            Some(r) => *t = r,
            None => {
                t.messages.retain(|m| !m.id.starts_with("out:"));
                t.history_id = 0;
            }
        }
        !t.messages.is_empty()
    });
    let names = acct.clips.names();
    let clips = inbox.iter().flat_map(|t| &t.messages).filter_map(|m| Some((m.id.clone(), names.get(&m.id)?.clone()))).collect();
    let c = Cached {
        labels: acct.labels.clone(),
        clips,
        inbox,
        est: acct.lists.get(&HOME).map_or(0, |l| l.est),
        history: acct.history,
        exact: true,
        contacts: acct.contacts.iter().take(3000).cloned().collect(),
        contacts_asked: acct.contacts_asked,
        written: acct.written.clone(),
        tabs_seen: acct.tabs_seen.clone(),
        all_mail: true,
        further: both.is_some_and(|l| l.next.is_some() || l.threads.len() > size),
    };
    if let Ok(s) = serde_json::to_string(&c) {
        crate::config::write_atomic(&cache_path(&acct.info.email), s);
    }
}

pub fn forget_cache(email: &str) {
    let _ = std::fs::remove_file(cache_path(email));
}
