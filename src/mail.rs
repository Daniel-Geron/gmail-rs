//! Accounts and their mail as the window sees it, plus the plumbing that runs Gmail requests
//! on background threads and hands the answers back to the UI.

use crate::api::Api;
use crate::config::AccountInfo;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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
}

impl Folder {
    /// (labelIds, q) for threads.list
    pub fn query(&self, tabs: bool) -> (Vec<String>, String) {
        match self {
            Folder::Inbox if tabs => (vec![INBOX.into(), CAT_PERSONAL.into()], String::new()),
            Folder::Inbox => (vec![INBOX.into()], String::new()),
            Folder::Tab(c) => (vec![INBOX.into(), c.clone()], String::new()),
            Folder::Label(l) => (vec![l.clone()], String::new()),
            Folder::All => (vec![], String::new()),
            Folder::Search(q) => (vec![], q.clone()),
        }
    }

    pub fn title(&self, labels: &[Label]) -> String {
        match self {
            Folder::Inbox | Folder::Tab(_) => "Inbox".into(),
            Folder::All => "All Mail".into(),
            Folder::Search(q) => format!("Search results for \"{q}\""),
            Folder::Label(id) => system_name(id).map(String::from).unwrap_or_else(|| labels.iter().find(|l| l.id == *id).map(|l| l.name.clone()).unwrap_or_else(|| id.clone())),
        }
    }

    /// The label a conversation leaves when it's archived or moved from here.
    pub fn home_label(&self) -> Option<&str> {
        match self {
            Folder::Inbox | Folder::Tab(_) => Some(INBOX),
            Folder::Label(l) if l != STARRED && l != IMPORTANT && l != SENT && l != DRAFT && !l.starts_with("CATEGORY_") && l != "SCHEDULED" => Some(l),
            _ => None,
        }
    }

    pub fn is_inbox(&self) -> bool {
        matches!(self, Folder::Inbox | Folder::Tab(_))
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
    /// inbox tab -> (unread count, a few senders)
    pub tabs: HashMap<String, (u32, Vec<String>)>,
    /// inbox tab -> its unread count when last looked at ("N new" counts from there)
    pub tabs_seen: HashMap<String, u32>,
    pub last_poll: f64,
    pub polling: bool,
    pub unread: u32,
    /// the address book: everyone seen in this account's mail (for the To box)
    pub contacts: Vec<Address>,
}

impl Account {
    pub fn label(&self, id: &str) -> Option<&Label> {
        self.labels.iter().find(|l| l.id == id)
    }

    pub fn label_unread(&self, id: &str) -> u32 {
        self.label(id).map_or(0, |l| l.threads_unread)
    }

    pub fn cache_thread(&mut self, t: Thread) {
        for m in &t.messages {
            for a in std::iter::once(&m.from).chain(m.to.iter()).chain(m.cc.iter()) {
                if !a.email.is_empty() && !a.email.eq_ignore_ascii_case(&self.info.email) && !self.contacts.iter().any(|c| c.email.eq_ignore_ascii_case(&a.email)) {
                    self.contacts.push(a.clone());
                }
            }
        }
        self.thread_order.retain(|x| *x != t.id);
        self.thread_order.push(t.id.clone());
        self.threads.insert(t.id.clone(), t);
        while self.thread_order.len() > 40 {
            let old = self.thread_order.remove(0);
            self.threads.remove(&old);
        }
    }

    /// Applies a label change to everything shown, right away (the request follows).
    pub fn apply_labels(&mut self, ids: &[String], add: &[&str], remove: &[&str]) {
        for list in self.lists.values_mut() {
            for t in list.threads.iter_mut().filter(|t| ids.contains(&t.id)) {
                for a in add {
                    t.add_label(a);
                }
                for r in remove {
                    t.remove_label(r);
                }
            }
        }
        for id in ids {
            if let Some(t) = self.threads.get_mut(id) {
                for m in &mut t.messages {
                    for a in add {
                        if !m.labels.iter().any(|x| x == a) {
                            m.labels.push(a.to_string());
                        }
                    }
                    m.labels.retain(|x| !remove.contains(&x.as_str()));
                }
            }
        }
        // unread counts
        if add.contains(&UNREAD) || remove.contains(&UNREAD) {
            let delta: i64 = if add.contains(&UNREAD) { ids.len() as i64 } else { -(ids.len() as i64) };
            for l in &mut self.labels {
                if l.id == INBOX || l.id.starts_with("CATEGORY_") {
                    l.threads_unread = (l.threads_unread as i64 + delta).max(0) as u32;
                }
            }
            if let Some(i) = self.labels.iter().find(|l| l.id == INBOX) {
                self.unread = i.threads_unread;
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
    Save(std::path::PathBuf),
    Open(String),
}

pub enum Ev {
    Labels(String, Result<Vec<Label>, String>),
    List { acct: String, folder: Folder, page: usize, seq: u64, res: Result<(Vec<ThreadSummary>, Option<String>, u32), String> },
    Thread { acct: String, id: String, res: Result<Thread, String> },
    History { acct: String, res: Result<(u64, bool), String>, expired: bool },
    Unread { acct: String, n: u32 },
    Tab { acct: String, tab: String, n: u32, names: Vec<String> },
    Done { acct: String, what: String, res: Result<(), String> },
    /// on failure the message comes back so it can be reopened
    Sent { acct: String, res: Result<String, (String, Box<crate::compose::Compose>)> },
    Draft { acct: String, compose: u64, res: Result<String, String> },
    Bytes { acct: String, key: String, res: Result<Vec<u8>, String>, purpose: Purpose },
    SignedIn(Result<(crate::auth::UserInfo, crate::auth::Grant), String>),
    NewLabel { acct: String, res: Result<Label, String>, apply_to: Vec<String> },
    AllIds { acct: String, res: Result<Vec<String>, String> },
}

pub struct Hub {
    pub tx: Sender<Ev>,
    pub rx: Receiver<Ev>,
    ctx: egui::Context,
}

impl Hub {
    pub fn new(ctx: &egui::Context) -> Hub {
        let (tx, rx) = channel();
        Hub { tx, rx, ctx: ctx.clone() }
    }

    /// Runs `f` on its own thread and delivers what it returns.
    pub fn run(&self, f: impl FnOnce() -> Ev + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let ev = f();
            let _ = tx.send(ev);
            ctx.request_repaint();
        });
    }

    pub fn send_now(&self, ev: Ev) {
        let _ = self.tx.send(ev);
        self.ctx.request_repaint();
    }
}

// ------------------------------------------------------------------ disk cache

#[derive(Serialize, Deserialize, Default)]
struct Cached {
    labels: Vec<Label>,
    inbox: Vec<ThreadSummary>,
    est: u32,
    history: u64,
    #[serde(default)]
    contacts: Vec<Address>,
    #[serde(default)]
    tabs_seen: HashMap<String, u32>,
    /// `inbox` holds All Mail (the start folder) rather than the inbox (caches from before).
    #[serde(default)]
    all_mail: bool,
}

fn cache_path(email: &str) -> std::path::PathBuf {
    crate::config::cache_dir().join(format!("{:016x}.json", crate::images::hash(&email.to_lowercase())))
}

/// Where the app starts and where the logo, Esc from search and switching account go.
pub const HOME: Folder = Folder::All;

/// The labels and first All Mail page from last time, so the window has something to show at once.
pub fn load_cache(acct: &mut Account, tabs: bool) {
    let Some(c) = std::fs::read_to_string(cache_path(&acct.info.email)).ok().and_then(|s| serde_json::from_str::<Cached>(&s).ok()) else { return };
    acct.labels = c.labels;
    acct.unread = acct.label_unread(INBOX);
    acct.contacts = c.contacts;
    acct.tabs_seen = c.tabs_seen;
    let _ = tabs;
    if !c.all_mail {
        return;
    }
    acct.lists.insert(HOME, List { threads: c.inbox, est: c.est, tokens: vec![None], loaded: true, ..Default::default() });
}

pub fn save_cache(acct: &Account) {
    if acct.api.is_none() {
        return;
    }
    let inbox = acct.lists.get(&HOME).filter(|l| l.page == 0).map(|l| l.threads.clone()).unwrap_or_default();
    let c = Cached { labels: acct.labels.clone(), inbox, est: acct.lists.get(&HOME).map_or(0, |l| l.est), history: acct.history, contacts: acct.contacts.iter().take(2000).cloned().collect(), tabs_seen: acct.tabs_seen.clone(), all_mail: true };
    if let Ok(s) = serde_json::to_string(&c) {
        crate::config::write_atomic(&cache_path(&acct.info.email), s);
    }
}

pub fn forget_cache(email: &str) {
    let _ = std::fs::remove_file(cache_path(email));
}
