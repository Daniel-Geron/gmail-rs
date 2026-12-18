//! The window: state, background answers, user actions, keyboard shortcuts. The drawing is in
//! top.rs (search bar, accounts), nav.rs (left column), list.rs, reader.rs, compose.rs and
//! settings.rs.

use crate::api::{self, Api};
use crate::auth;
use crate::compose::{Compose, Kind};
use crate::config::{self, AccountInfo, ClientCreds, Settings, ThemePref};
use crate::images::Images;
use crate::mail::{self, Account, Ev, Folder, Hub, List, Purpose};
use crate::model::*;
use crate::render::Block;
use crate::theme::{self, Pal};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Mail,
    Settings,
}

#[derive(Clone, Debug)]
pub enum Act {
    Open(String),
    CloseThread,
    Go(Folder),
    Switch(usize),
    /// label changes: ids, add, remove, toast text, take the rows out of the current list
    Modify { ids: Vec<String>, add: Vec<String>, remove: Vec<String>, toast: Option<String>, drop: bool, undo: bool },
    Trash(Vec<String>),
    Untrash(Vec<String>),
    DeleteForever(Vec<String>),
    Page(i32),
    Refresh,
    Reply(String, Kind),
    EditDraft(String),
    SignIn,
    SignOut(usize),
    Search(String),
    Link(String),
    Download { msg: String, att: usize, open: bool },
    ShowOriginal(String),
    Neighbor(i32),
    Undo(u64),
    NewLabel(String, Vec<String>),
    SelectAllMatching,
    EmptyFolder(String),
    MarkAllRead,
    Settings,
    ComposeNew,
    AllowImages(String),
}

#[derive(Clone)]
pub enum UndoKind {
    Labels { acct: String, ids: Vec<String>, add: Vec<String>, remove: Vec<String>, folder: Folder, rows: Vec<(usize, ThreadSummary)> },
    Untrash { acct: String, ids: Vec<String>, folder: Folder, rows: Vec<(usize, ThreadSummary)> },
    Send(u64),
}

pub struct Toast {
    pub id: u64,
    pub text: String,
    pub until: f64,
    pub undo: Option<UndoKind>,
    /// open this conversation ("View message")
    pub view: Option<(String, String)>,
}

pub struct PendingSend {
    pub at: f64,
    pub compose: Compose,
    pub toast: u64,
}

pub enum Popup {
    Labels { ids: Vec<String>, filter: String, checked: HashMap<String, bool>, mv: bool },
    NewLabel { name: String, apply: Vec<String> },
    Confirm { text: String, act: Act },
    Help,
}

pub struct App {
    pub ctx: egui::Context,
    pub s: Settings,
    pub pal: Pal,
    pub demo: bool,
    pub client: Option<ClientCreds>,
    pub hub: Hub,
    pub accts: Vec<Account>,
    pub cur: usize,
    pub folder: Folder,
    pub open: Option<String>,
    pub selected: HashSet<String>,
    pub all_matching: bool,
    pub cursor: Option<usize>,
    pub search: String,
    pub focus_search: bool,
    pub images: Images,
    pub composes: Vec<Compose>,
    pub next_id: u64,
    pub toasts: Vec<Toast>,
    pub sends: Vec<PendingSend>,
    pub signing_in: Option<Arc<AtomicBool>>,
    pub sign_in_error: Option<String>,
    pub page: Page,
    pub account_menu: bool,
    /// label changes made in the last few seconds, re-applied to list data that may predate them
    pub recent_mods: Vec<(f64, String, Vec<String>, Vec<String>, Vec<String>)>,
    /// frame the account menu opened on (the opening click isn't a click elsewhere)
    pub account_menu_frame: u64,
    pub nav_more: bool,
    pub nav_cats: bool,
    pub bodies: HashMap<String, (Vec<Block>, bool)>,
    pub expanded: HashSet<String>,
    pub show_all_msgs: bool,
    pub allow_images: HashSet<String>,
    pub thread_error: Option<String>,
    pub acts: Vec<Act>,
    pub popup: Option<Popup>,
    pub key_g: Option<f64>,
    pub hover_link: Option<String>,
    pub title: String,
    pub list_scroll_top: bool,
    pub adv: Option<crate::top::Advanced>,
    pub first_frame: bool,
    pub settings_tab: u8,
    pub last_poll_others: f64,
    pub last_open_check: f64,
    pub hovered_row: Option<String>,
    pub drag_label: Option<String>,
}

pub fn now(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let demo = std::env::args().any(|a| a == "--demo");
        theme::setup_fonts(ctx);
        theme::setup_style(ctx);
        crate::images::prune_cache();
        let mut s = Settings::load();
        if demo {
            s.accounts = crate::demo::accounts();
            s.active = s.accounts[0].email.clone();
            if let Ok(t) = std::env::var("GM_DEMO_THEME") {
                s.theme = if t == "dark" { ThemePref::Dark } else { ThemePref::Light };
            }
        }
        ctx.set_theme(match s.theme {
            ThemePref::System => egui::ThemePreference::System,
            ThemePref::Light => egui::ThemePreference::Light,
            ThemePref::Dark => egui::ThemePreference::Dark,
        });
        let client = config::load_client();
        let mut accts = vec![];
        for (i, info) in s.accounts.iter().enumerate() {
            let mut a = Account { info: info.clone(), ..Default::default() };
            if demo {
                a.labels = crate::demo::labels(i);
                a.unread = a.label_unread(INBOX);
            } else {
                if let (Some(c), Some(r)) = (&client, auth::stored_refresh_token(&info.email)) {
                    a.api = Some(Api::new(c.clone(), r));
                } else {
                    a.error = Some(auth::REAUTH.into());
                }
                mail::load_cache(&mut a, s.tabs(&info.email));
            }
            accts.push(a);
        }
        let cur = accts.iter().position(|a| a.info.email == s.active).unwrap_or(0);
        let mut app = App {
            ctx: ctx.clone(),
            pal: theme::pal(false),
            demo,
            client,
            hub: Hub::new(ctx),
            accts,
            cur,
            folder: crate::mail::HOME,
            open: None,
            selected: HashSet::new(),
            all_matching: false,
            cursor: None,
            search: String::new(),
            focus_search: false,
            images: Images::new(ctx),
            composes: vec![],
            next_id: 1,
            toasts: vec![],
            sends: vec![],
            signing_in: None,
            sign_in_error: None,
            page: Page::Mail,
            account_menu: false,
            recent_mods: vec![],
            account_menu_frame: 0,
            nav_more: false,
            nav_cats: false,
            bodies: HashMap::new(),
            expanded: HashSet::new(),
            show_all_msgs: false,
            allow_images: HashSet::new(),
            thread_error: None,
            acts: vec![],
            popup: None,
            key_g: None,
            hover_link: None,
            title: String::new(),
            list_scroll_top: false,
            adv: None,
            first_frame: true,
            settings_tab: 0,
            last_poll_others: 0.0,
            last_open_check: 0.0,
            hovered_row: None,
            drag_label: None,
            s,
        };
        if !app.demo && !app.accts.is_empty() {
            if app.s.notifications {
                crate::notify::set_autostart(true);
                crate::notify::start_agent();
            }
            crate::notify::register();
        }
        // test hooks
        if let Ok(f) = std::env::var("GM_TEST_FOLDER") {
            app.folder = match f.as_str() {
                "inbox" => Folder::Inbox,
                "starred" => Folder::Label(STARRED.into()),
                "sent" => Folder::Label(SENT.into()),
                "promotions" => Folder::Tab(CAT_PROMOTIONS.into()),
                "settings" => {
                    app.page = Page::Settings;
                    Folder::Inbox
                }
                other => Folder::Search(other.into()),
            };
        }
        if let Ok(id) = std::env::var("GM_TEST_OPEN") {
            app.acts.push(Act::Open(id));
        }
        if std::env::var_os("GM_TEST_COMPOSE").is_some() {
            app.acts.push(Act::ComposeNew);
        }
        if std::env::var_os("GM_TEST_ACCOUNTS").is_some() {
            app.account_menu = true;
        }
        app.check_open_request();
        app
    }

    pub fn acct(&self) -> Option<&Account> {
        self.accts.get(self.cur)
    }

    pub fn acct_mut(&mut self) -> Option<&mut Account> {
        self.accts.get_mut(self.cur)
    }

    pub fn me(&self) -> String {
        self.acct().map(|a| a.info.email.clone()).unwrap_or_default()
    }

    pub fn tabs_on(&self) -> bool {
        self.s.tabs(&self.me())
    }

    pub fn list(&self) -> Option<&List> {
        self.acct()?.lists.get(&self.folder)
    }

    pub fn toast(&mut self, text: impl Into<String>, undo: Option<UndoKind>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let until = now(&self.ctx) + if undo.is_some() { 10.0 } else { 6.0 };
        self.toasts.retain(|t| matches!(t.undo, Some(UndoKind::Send(_))) && t.until > now(&self.ctx));
        self.toasts.push(Toast { id, text: text.into(), until, undo, view: None });
        id
    }

    // ------------------------------------------------------------------ requests

    pub fn load_labels(&mut self, idx: usize) {
        let Some(a) = self.accts.get(idx) else { return };
        let email = a.info.email.clone();
        if self.demo {
            let l = crate::demo::labels(idx);
            self.hub.send_now(Ev::Labels(email.clone(), Ok(l)));
            for (tab, n, names) in crate::demo::tab_counts(idx) {
                self.hub.send_now(Ev::Tab { acct: email.clone(), tab, n, names });
            }
            return;
        }
        let Some(api) = a.api.clone() else { return };
        let tabs = self.s.tabs(&email);
        let e = email.clone();
        self.hub.run(move || Ev::Labels(e, api.labels()));
        if tabs {
            for tab in [CAT_PROMOTIONS, CAT_SOCIAL, CAT_UPDATES, CAT_FORUMS] {
                let api = a.api.clone().unwrap();
                let e = email.clone();
                self.hub.run(move || {
                    let (n, names) = match api.threads(&[INBOX, tab, UNREAD], "", None, 3) {
                        Ok((t, next, _)) => {
                            let n = if next.is_some() { api.count_threads(&[INBOX, tab, UNREAD]).unwrap_or(t.len() as u32) } else { t.len() as u32 };
                            (n, t.iter().filter_map(|t| t.messages.last().map(|m| short_sender(m))).collect())
                        }
                        Err(_) => (0, vec![]),
                    };
                    Ev::Tab { acct: e, tab: tab.to_string(), n, names }
                });
            }
        }
    }

    /// Loads (or reloads) a page of the current folder.
    pub fn load_list(&mut self, page: usize, quiet: bool) {
        let folder = self.folder.clone();
        let tabs = self.tabs_on();
        let size = self.s.page_size.clamp(10, 100);
        let demo = self.demo;
        let cur = self.cur;
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        let email = a.info.email.clone();
        let list = a.lists.entry(folder.clone()).or_default();
        list.seq += 1;
        let seq = list.seq;
        list.loading = true;
        if !quiet {
            list.error = None;
        }
        if list.tokens.is_empty() {
            list.tokens.push(None);
        }
        if demo {
            let t = crate::demo::threads(cur, &folder, tabs);
            let n = t.len() as u32;
            self.hub.send_now(Ev::List { acct: email, folder, page, seq, res: Ok((t, None, n)) });
            return;
        }
        let Some(api) = a.api.clone() else { return };
        let token = list.tokens.get(page).cloned().flatten();
        self.hub.run(move || {
            let (labels, q) = folder.query(tabs);
            let l: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let res = api.threads(&l, &q, token.as_deref(), size);
            Ev::List { acct: email, folder, page, seq, res }
        });
    }

    pub fn open_thread(&mut self, id: &str) {
        self.open = Some(id.to_string());
        self.thread_error = None;
        self.show_all_msgs = false;
        self.expanded.clear();
        self.page = Page::Mail;
        let cur = self.cur;
        let demo = self.demo;
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        let email = a.info.email.clone();
        // mark read right away, like Gmail
        let unread = a.lists.values().flat_map(|l| l.threads.iter()).find(|t| t.id == id).is_some_and(|t| t.unread());
        if unread {
            self.acts.push(Act::Modify { ids: vec![id.to_string()], add: vec![], remove: vec![UNREAD.into()], toast: None, drop: false, undo: false });
        }
        if demo {
            let res = crate::demo::thread(cur, id).ok_or_else(|| "Not found".to_string());
            self.hub.send_now(Ev::Thread { acct: email, id: id.to_string(), res });
            return;
        }
        let Some(api) = a.api.clone() else { return };
        let id = id.to_string();
        self.hub.run(move || {
            let res = api.thread(&id);
            Ev::Thread { acct: email, id, res }
        });
    }

    fn poll(&mut self, idx: usize) {
        let Some(a) = self.accts.get_mut(idx) else { return };
        let Some(api) = a.api.clone() else { return };
        if a.polling {
            return;
        }
        a.polling = true;
        a.last_poll = now(&self.ctx);
        let email = a.info.email.clone();
        let start = a.history;
        self.hub.run(move || {
            if start == 0 {
                return match api.profile() {
                    Ok((_, h)) => Ev::History { acct: email, res: Ok((h, false)), expired: false },
                    Err(e) => Ev::History { acct: email, res: Err(e), expired: false },
                };
            }
            match api.history(start) {
                Ok(h) => Ev::History { acct: email, res: Ok((h.history_id, h.changed)), expired: false },
                Err(api::HistoryErr::Expired) => {
                    let h = api.profile().map(|p| p.1).unwrap_or(0);
                    Ev::History { acct: email, res: Ok((h, true)), expired: true }
                }
                Err(api::HistoryErr::Other(e)) => Ev::History { acct: email, res: Err(e), expired: false },
            }
        });
    }

    fn poll_unread(&mut self, idx: usize) {
        let Some(a) = self.accts.get(idx) else { return };
        let Some(api) = a.api.clone() else { return };
        let email = a.info.email.clone();
        self.hub.run(move || match api.unread_count(INBOX) {
            Ok(n) => Ev::Unread { acct: email, n },
            Err(_) => Ev::Unread { acct: email, n: u32::MAX },
        });
    }

    pub fn fetch_bytes(&mut self, msg: &str, att_id: &str, key: String, purpose: Purpose) {
        let Some(a) = self.acct() else { return };
        let email = a.info.email.clone();
        if self.demo {
            let res = if matches!(purpose, Purpose::Inline) { Err("demo".to_string()) } else { Ok(b"demo file".to_vec()) };
            self.hub.send_now(Ev::Bytes { acct: email, key, res, purpose });
            return;
        }
        let Some(api) = a.api.clone() else { return };
        let (msg, att) = (msg.to_string(), att_id.to_string());
        self.hub.run(move || {
            let res = api.attachment(&msg, &att);
            Ev::Bytes { acct: email, key, res, purpose }
        });
    }

    // ------------------------------------------------------------------ answers

    fn idx_of(&self, email: &str) -> Option<usize> {
        self.accts.iter().position(|a| a.info.email == email)
    }

    fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::Labels(acct, res) => {
                let Some(i) = self.idx_of(&acct) else { return };
                match res {
                    Ok(l) => {
                        let a = &mut self.accts[i];
                        a.labels = l;
                        a.unread = a.label_unread(INBOX);
                        a.error = None;
                        mail::save_cache(a);
                    }
                    Err(e) => self.account_error(i, e),
                }
            }
            Ev::Tab { acct, tab, n, names } => {
                if let Some(i) = self.idx_of(&acct) {
                    self.accts[i].tabs.insert(tab, (n, names));
                }
            }
            Ev::List { acct, folder, page, seq, res } => {
                let Some(i) = self.idx_of(&acct) else { return };
                let is_current = i == self.cur && folder == self.folder;
                let tabs_on = self.s.tabs(&acct);
                let a = &mut self.accts[i];
                let single = match &folder {
                    Folder::Label(id) => Some(id.as_str()),
                    Folder::Inbox if !tabs_on => Some(INBOX),
                    _ => None,
                };
                let total = single.and_then(|id| a.label(id)).map(|l| l.threads_total).filter(|t| *t > 0);
                let Some(list) = a.lists.get_mut(&folder) else { return };
                if list.seq != seq {
                    return;
                }
                list.loading = false;
                match res {
                    Ok((threads, next, est)) => {
                        list.page = page;
                        list.loaded = true;
                        list.error = None;
                        let shown = threads.len() as u32 + (page as u32 * self.s.page_size);
                        // Gmail's estimate is rough (often exactly 201): a plain label knows its
                        // real total; anything else with more pages shows "of many"
                        list.est = match total {
                            Some(t) => t.max(shown),
                            None if next.is_some() => 0,
                            None => shown,
                        };
                        let _ = est;
                        list.threads = threads;
                        let t_now = now(&self.ctx);
                        self.recent_mods.retain(|m| t_now - m.0 < 15.0);
                        for (_, who, ids, add, remove) in &self.recent_mods {
                            if *who == acct {
                                for t in list.threads.iter_mut().filter(|t| ids.contains(&t.id)) {
                                    add.iter().for_each(|l| t.add_label(l));
                                    remove.iter().for_each(|l| t.remove_label(l));
                                }
                                // archived/moved out a moment ago: don't let stale data bring it back
                                if let Some(h) = folder.home_label() {
                                    if remove.iter().any(|r| r == h) {
                                        list.threads.retain(|t| !ids.contains(&t.id));
                                    }
                                }
                            }
                        }
                        list.next = next.clone();
                        list.tokens.truncate(page + 1);
                        if next.is_some() {
                            list.tokens.push(next);
                        }
                        // the open conversation's summary may have changed: reload it if so
                        a.error = None;
                        if folder == crate::mail::HOME && page == 0 {
                            mail::save_cache(a);
                        }
                        if is_current {
                            self.selected.retain(|id| self.accts[i].lists[&folder].threads.iter().any(|t| t.id == *id));
                        }
                    }
                    Err(e) => {
                        list.error = Some(e.clone());
                        self.account_error(i, e);
                    }
                }
            }
            Ev::Thread { acct, id, res } => {
                let Some(i) = self.idx_of(&acct) else { return };
                match res {
                    Ok(t) => {
                        if i == self.cur && self.open.as_deref() == Some(id.as_str()) {
                            // expand unread messages and the newest one
                            let n = t.messages.len();
                            for (k, m) in t.messages.iter().enumerate() {
                                if k + 1 == n || m.has(UNREAD) || m.has(DRAFT) && k + 1 >= n.saturating_sub(1) {
                                    self.expanded.insert(m.id.clone());
                                }
                            }
                            // a conversation that is only a draft: edit it
                            if t.messages.iter().all(|m| m.has(DRAFT)) {
                                if let Some(m) = t.messages.last().cloned() {
                                    self.open = None;
                                    let mut c = Compose::from_draft(self.next_id, &self.accts[i].info, &m);
                                    self.next_id += 1;
                                    self.find_draft_id(&mut c, &m.id);
                                    self.composes.push(c);
                                }
                            }
                        }
                        self.accts[i].cache_thread(t);
                    }
                    Err(e) => {
                        if i == self.cur && self.open.as_deref() == Some(id.as_str()) {
                            self.thread_error = Some(e.clone());
                        }
                        self.account_error(i, e);
                    }
                }
            }
            Ev::History { acct, res, expired } => {
                let Some(i) = self.idx_of(&acct) else { return };
                self.accts[i].polling = false;
                match res {
                    Ok((h, changed)) => {
                        let first = self.accts[i].history == 0;
                        self.accts[i].history = h;
                        self.accts[i].error = None;
                        if (changed || expired) && !first {
                            self.load_labels(i);
                            if i == self.cur {
                                let page = self.list().map_or(0, |l| l.page);
                                self.load_list(page, true);
                                if let Some(id) = self.open.clone() {
                                    // new replies in the open conversation
                                    let a = &self.accts[i];
                                    let email = a.info.email.clone();
                                    if let Some(api) = a.api.clone() {
                                        self.hub.run(move || {
                                            let res = api.thread(&id);
                                            Ev::Thread { acct: email, id, res }
                                        });
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => self.account_error(i, e),
                }
            }
            Ev::Unread { acct, n } => {
                if let Some(i) = self.idx_of(&acct) {
                    if n != u32::MAX {
                        self.accts[i].unread = n;
                        if let Some(l) = self.accts[i].labels.iter_mut().find(|l| l.id == INBOX) {
                            l.threads_unread = n;
                        }
                    }
                }
            }
            Ev::Done { acct, what, res } => {
                if let Err(e) = res {
                    self.toast(format!("Couldn't {what}: {e}"), None);
                    if let Some(i) = self.idx_of(&acct) {
                        self.account_error(i, e);
                        if i == self.cur {
                            let page = self.list().map_or(0, |l| l.page);
                            self.load_list(page, true);
                        }
                    }
                } else if let Some(i) = self.idx_of(&acct) {
                    // counts in the left column
                    if !self.demo {
                        let a = &self.accts[i];
                        if let Some(api) = a.api.clone() {
                            let e = a.info.email.clone();
                            self.hub.run(move || Ev::Labels(e, api.labels()));
                        }
                    }
                }
            }
            Ev::Sent { acct, res } => match res {
                Ok(id) => {
                    let t = self.toast("Message sent", None);
                    if let Some(toast) = self.toasts.iter_mut().find(|x| x.id == t) {
                        toast.view = Some((acct.clone(), id));
                    }
                    if let Some(i) = self.idx_of(&acct) {
                        if i == self.cur {
                            let page = self.list().map_or(0, |l| l.page);
                            self.load_list(page, true);
                            if let Some(id) = self.open.clone() {
                                self.open_thread_quiet(&id);
                            }
                        }
                    }
                }
                Err((e, c)) => {
                    // like Gmail: say so and reopen the message, nothing is lost
                    self.toast(format!("Couldn't send your message: {e}"), None);
                    let mut c = *c;
                    c.minimized = false;
                    c.closing = false;
                    self.composes.push(c);
                }
            },
            Ev::Draft { acct: _, compose, res } => {
                if let Some(c) = self.composes.iter_mut().find(|c| c.id == compose) {
                    c.saving = false;
                    match res {
                        Ok(id) => {
                            c.draft_id = Some(id);
                            c.saved_note = "Draft saved".into();
                        }
                        Err(e) => c.saved_note = format!("Couldn't save draft: {e}"),
                    }
                }
            }
            Ev::Bytes { acct: _, key, res, purpose } => match (res, purpose) {
                (Ok(b), Purpose::Inline) => self.images.provide(&key, b),
                (Err(_), Purpose::Inline) => {}
                (Ok(b), Purpose::Save(path)) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match std::fs::write(&path, b) {
                        Ok(()) => {
                            self.toast(format!("Saved {name} to Downloads"), None);
                            crate::sys::reveal(&path);
                        }
                        Err(e) => {
                            self.toast(format!("Couldn't save {name}: {e}"), None);
                        }
                    }
                }
                (Ok(b), Purpose::Open(name)) => {
                    let dir = std::env::temp_dir().join("gmail-rs");
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(crate::sys::safe_name(&name));
                    if std::fs::write(&path, b).is_ok() {
                        let _ = open::that_detached(&path);
                    }
                }
                (Err(e), _) => {
                    self.toast(format!("Download failed: {e}"), None);
                }
            },
            Ev::SignedIn(res) => {
                self.signing_in = None;
                match res {
                    Ok((u, g)) => self.add_account(u, g),
                    Err(e) => {
                        if e != "Sign-in cancelled." {
                            self.sign_in_error = Some(e);
                        }
                    }
                }
            }
            Ev::NewLabel { acct, res, apply_to } => match res {
                Ok(l) => {
                    let id = l.id.clone();
                    let name = l.name.clone();
                    if let Some(i) = self.idx_of(&acct) {
                        self.accts[i].labels.push(l);
                    }
                    if !apply_to.is_empty() {
                        self.acts.push(Act::Modify { ids: apply_to, add: vec![id], remove: vec![], toast: Some(format!("Labeled \"{name}\"")), drop: false, undo: true });
                    } else {
                        self.toast(format!("Label \"{name}\" created"), None);
                    }
                }
                Err(e) => {
                    self.toast(format!("Couldn't create the label: {e}"), None);
                }
            },
            Ev::AllIds { acct: _, res } => match res {
                Ok(ids) => {
                    self.selected = ids.into_iter().collect();
                    self.all_matching = true;
                }
                Err(e) => {
                    self.toast(format!("Couldn't select all: {e}"), None);
                }
            },
        }
    }

    fn open_thread_quiet(&mut self, id: &str) {
        let Some(a) = self.acct() else { return };
        let email = a.info.email.clone();
        if let Some(api) = a.api.clone() {
            let id = id.to_string();
            self.hub.run(move || {
                let res = api.thread(&id);
                Ev::Thread { acct: email, id, res }
            });
        }
    }

    fn account_error(&mut self, i: usize, e: String) {
        if e == auth::REAUTH || e == api::API_OFF || e.contains("invalid_grant") {
            self.accts[i].error = Some(e);
        } else if e.starts_with("Network error") {
            self.accts[i].error = Some("Offline. Trying again…".into());
        }
    }

    fn find_draft_id(&mut self, c: &mut Compose, msg_id: &str) {
        let Some(a) = self.acct() else { return };
        let Some(api) = a.api.clone() else { return };
        let email = a.info.email.clone();
        let id = c.id;
        let msg = msg_id.to_string();
        self.hub.run(move || Ev::Draft { acct: email, compose: id, res: api.draft_for_message(&msg).and_then(|d| d.ok_or_else(|| "draft not found".to_string())) });
    }

    fn add_account(&mut self, u: auth::UserInfo, g: auth::Grant) {
        let Some(client) = self.client.clone() else { return };
        if let Err(e) = auth::store_refresh_token(&u.email, &g.refresh) {
            self.sign_in_error = Some(e);
            return;
        }
        let info = AccountInfo { email: u.email.clone(), name: u.name.clone(), picture: u.picture.clone() };
        let api = Api::with_token(client, g.refresh.clone(), g.access.clone(), g.expires_in);
        let idx = match self.accts.iter().position(|a| a.info.email.eq_ignore_ascii_case(&u.email)) {
            Some(i) => {
                self.accts[i].api = Some(api);
                self.accts[i].info = info.clone();
                self.accts[i].error = None;
                if let Some(x) = self.s.accounts.iter_mut().find(|x| x.email.eq_ignore_ascii_case(&u.email)) {
                    *x = info;
                }
                i
            }
            None => {
                self.accts.push(Account { info: info.clone(), api: Some(api), ..Default::default() });
                self.s.accounts.push(info);
                self.accts.len() - 1
            }
        };
        self.s.save();
        self.switch(idx);
        if self.s.notifications {
            crate::notify::set_autostart(true);
            crate::notify::start_agent();
            crate::notify::poke_agent();
        }
        crate::notify::register();
        self.toast(format!("Signed in as {}", u.email), None);
    }

    pub fn switch(&mut self, idx: usize) {
        if idx >= self.accts.len() {
            return;
        }
        self.cur = idx;
        self.s.active = self.accts[idx].info.email.clone();
        self.s.save();
        self.folder = crate::mail::HOME;
        self.open = None;
        self.selected.clear();
        self.all_matching = false;
        self.cursor = None;
        self.search.clear();
        self.page = Page::Mail;
        self.account_menu = false;
        self.list_scroll_top = true;
        let fresh = self.accts[idx].lists.get(&crate::mail::HOME).is_none_or(|l| !l.loading);
        if fresh {
            self.load_list(0, self.accts[idx].lists.contains_key(&crate::mail::HOME));
        }
        self.load_labels(idx);
        if !self.demo {
            self.poll(idx);
        }
    }

    pub fn start_sign_in(&mut self) {
        let Some(client) = self.client.clone() else {
            self.sign_in_error = Some("No Google OAuth client found. Put your client_secret.json in %APPDATA%\\gmail-rs.".into());
            return;
        };
        if self.signing_in.is_some() {
            return;
        }
        self.sign_in_error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.signing_in = Some(cancel.clone());
        self.hub.run(move || {
            let r = auth::sign_in(&client, &cancel, None).and_then(|g| {
                let u = auth::user_info(&g.access)?;
                Ok((u, g))
            });
            Ev::SignedIn(r)
        });
    }

    pub fn cancel_sign_in(&mut self) {
        if let Some(c) = self.signing_in.take() {
            c.store(true, Ordering::Relaxed);
        }
    }

    fn sign_out(&mut self, idx: usize) {
        let Some(a) = self.accts.get(idx) else { return };
        let email = a.info.email.clone();
        if let Some(r) = auth::stored_refresh_token(&email) {
            std::thread::spawn(move || auth::revoke(&r));
        }
        auth::clear_refresh_token(&email);
        mail::forget_cache(&email);
        self.accts.remove(idx);
        self.s.accounts.retain(|x| x.email != email);
        self.s.notify.remove(&email);
        self.s.save();
        crate::notify::poke_agent();
        if self.accts.is_empty() {
            self.cur = 0;
            self.account_menu = false;
        } else {
            self.switch(idx.min(self.accts.len() - 1));
        }
        self.toast(format!("Signed out of {email}"), None);
    }

    // ------------------------------------------------------------------ actions

    pub fn thread_ids_in_view(&self) -> Vec<String> {
        self.list().map(|l| l.threads.iter().map(|t| t.id.clone()).collect()).unwrap_or_default()
    }

    /// Ids an action applies to: the open conversation, else the checked ones.
    pub fn targets(&self) -> Vec<String> {
        if let Some(o) = &self.open {
            return vec![o.clone()];
        }
        let mut v: Vec<String> = self.thread_ids_in_view().into_iter().filter(|id| self.selected.contains(id)).collect();
        if self.all_matching {
            for id in &self.selected {
                if !v.contains(id) {
                    v.push(id.clone());
                }
            }
        }
        if v.is_empty() {
            if let (Some(c), Some(l)) = (self.cursor, self.list()) {
                if let Some(t) = l.threads.get(c) {
                    v.push(t.id.clone());
                }
            }
        }
        v
    }

    fn after_leaving(&mut self, ids: &[String]) {
        // the open conversation left this view: go on per the setting
        if let Some(o) = self.open.clone() {
            if ids.contains(&o) {
                let pos = self.list().and_then(|l| l.threads.iter().position(|t| t.id == o));
                let next = match self.s.after_action {
                    config::AfterAction::List => None,
                    config::AfterAction::Older => pos.and_then(|p| self.list().and_then(|l| l.threads.get(p + 1)).map(|t| t.id.clone())),
                    config::AfterAction::Newer => pos.filter(|p| *p > 0).and_then(|p| self.list().and_then(|l| l.threads.get(p - 1)).map(|t| t.id.clone())),
                };
                match next {
                    Some(n) => self.open_thread(&n),
                    None => self.open = None,
                }
            }
        }
    }

    fn modify(&mut self, ids: Vec<String>, add: Vec<String>, remove: Vec<String>, toast: Option<String>, drop: bool, undo: bool) {
        if ids.is_empty() {
            return;
        }
        let folder = self.folder.clone();
        let demo = self.demo;
        if drop {
            self.after_leaving(&ids);
        }
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        let email = a.info.email.clone();
        let rows: Vec<(usize, ThreadSummary)> = a.lists.get(&folder).map(|l| l.threads.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect()).unwrap_or_default();
        let add_r: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
        let rem_r: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
        a.apply_labels(&ids, &add_r, &rem_r);
        self.remember_mod(&email, &ids, &add, &remove);
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        if drop {
            a.drop_from(&folder, &ids);
            // and from the other inbox lists
            if folder.is_inbox() {
                for f in [Folder::Inbox, Folder::Tab(CAT_PROMOTIONS.into()), Folder::Tab(CAT_SOCIAL.into()), Folder::Tab(CAT_UPDATES.into()), Folder::Tab(CAT_FORUMS.into())] {
                    a.drop_from(&f, &ids);
                }
            }
        }
        for id in &ids {
            self.selected.remove(id);
        }
        if self.selected.is_empty() {
            self.all_matching = false;
        }
        let u = undo.then(|| UndoKind::Labels { acct: email.clone(), ids: ids.clone(), add: add.clone(), remove: remove.clone(), folder: folder.clone(), rows });
        if let Some(t) = toast {
            self.toast(t, u);
        }
        if demo {
            return;
        }
        let Some(api) = self.accts[self.cur].api.clone() else { return };
        self.hub.run(move || {
            let a: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
            let r: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
            Ev::Done { acct: email, what: "update the conversation".into(), res: api.modify_threads(&ids, &a, &r) }
        });
    }

    /// Notes a label change so list data fetched just before it doesn't undo it on screen.
    /// An exact reversal (undo) cancels the earlier change instead.
    fn remember_mod(&mut self, email: &str, ids: &[String], add: &[String], remove: &[String]) {
        if let Some(k) = self.recent_mods.iter().position(|m| m.1 == email && m.2 == ids && m.3 == remove && m.4 == add) {
            self.recent_mods.remove(k);
            return;
        }
        self.recent_mods.push((now(&self.ctx), email.to_string(), ids.to_vec(), add.to_vec(), remove.to_vec()));
    }

    fn trash(&mut self, ids: Vec<String>, undo_trash: bool) {
        if ids.is_empty() {
            return;
        }
        let folder = self.folder.clone();
        if !undo_trash {
            self.after_leaving(&ids);
        }
        let demo = self.demo;
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        let email = a.info.email.clone();
        let rows: Vec<(usize, ThreadSummary)> = a.lists.get(&folder).map(|l| l.threads.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect()).unwrap_or_default();
        if !undo_trash {
            let folders: Vec<Folder> = a.lists.keys().cloned().collect();
            for f in folders {
                a.drop_from(&f, &ids);
            }
        }
        for id in &ids {
            self.selected.remove(id);
        }
        let home: Vec<String> = folder.home_label().map(|h| vec![h.to_string()]).unwrap_or_default();
        if undo_trash {
            self.remember_mod(&email, &ids, &home, &[TRASH.to_string()]);
        } else {
            self.remember_mod(&email, &ids, &[TRASH.to_string()], &home);
        }
        if !undo_trash {
            let n = ids.len();
            let text = if n == 1 { "Conversation moved to Trash.".to_string() } else { format!("{n} conversations moved to Trash.") };
            self.toast(text, Some(UndoKind::Untrash { acct: email.clone(), ids: ids.clone(), folder, rows }));
        }
        if demo {
            return;
        }
        let Some(api) = self.accts[self.cur].api.clone() else { return };
        self.hub.run(move || Ev::Done { acct: email, what: "move to Trash".into(), res: api.trash_threads(&ids, undo_trash) });
    }

    fn undo(&mut self, toast: u64) {
        let Some(pos) = self.toasts.iter().position(|t| t.id == toast) else { return };
        let t = self.toasts.remove(pos);
        match t.undo {
            Some(UndoKind::Labels { acct, ids, add, remove, folder, rows }) => {
                let Some(i) = self.idx_of(&acct) else { return };
                self.remember_mod(&acct, &ids, &remove, &add);
                let a = &mut self.accts[i];
                let add_r: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
                let rem_r: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
                a.apply_labels(&ids, &add_r, &rem_r);
                if let Some(l) = a.lists.get_mut(&folder) {
                    for (idx, mut row) in rows {
                        if !l.threads.iter().any(|t| t.id == row.id) {
                            for x in &add_r {
                                row.add_label(x);
                            }
                            for x in &rem_r {
                                row.remove_label(x);
                            }
                            if !l.threads.iter().any(|t| t.id == row.id) {
                                l.threads.insert(idx.min(l.threads.len()), row);
                                l.est += 1;
                            }
                        }
                    }
                }
                self.toast("Action undone.", None);
                if !self.demo {
                    if let Some(api) = self.accts[i].api.clone() {
                        self.hub.run(move || {
                            let a: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
                            let r: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
                            Ev::Done { acct, what: "undo".into(), res: api.modify_threads(&ids, &a, &r) }
                        });
                    }
                }
            }
            Some(UndoKind::Untrash { acct, ids, folder, rows }) => {
                let Some(i) = self.idx_of(&acct) else { return };
                let home: Vec<String> = folder.home_label().map(|h| vec![h.to_string()]).unwrap_or_default();
                self.remember_mod(&acct, &ids, &home, &[TRASH.to_string()]);
                if let Some(l) = self.accts[i].lists.get_mut(&folder) {
                    for (idx, row) in rows {
                        if !l.threads.iter().any(|t| t.id == row.id) {
                            l.threads.insert(idx.min(l.threads.len()), row);
                            l.est += 1;
                        }
                    }
                }
                self.toast("Action undone.", None);
                if !self.demo {
                    if let Some(api) = self.accts[i].api.clone() {
                        self.hub.run(move || Ev::Done { acct, what: "undo".into(), res: api.trash_threads(&ids, true) });
                    }
                }
            }
            Some(UndoKind::Send(id)) => {
                if let Some(p) = self.sends.iter().position(|s| s.compose.id == id) {
                    let mut c = self.sends.remove(p).compose;
                    c.minimized = false;
                    self.composes.push(c);
                    self.toast("Sending undone.", None);
                }
            }
            None => {}
        }
    }

    fn apply(&mut self) {
        let acts = std::mem::take(&mut self.acts);
        for a in acts {
            self.act(a);
        }
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Open(id) => {
                self.account_menu = false;
                self.open_thread(&id);
            }
            Act::CloseThread => {
                self.open = None;
            }
            Act::Go(f) => {
                self.page = Page::Mail;
                self.open = None;
                self.selected.clear();
                self.all_matching = false;
                self.cursor = None;
                if !matches!(f, Folder::Search(_)) {
                    self.search.clear();
                }
                let same = self.folder == f;
                self.folder = f;
                self.list_scroll_top = true;
                let has = self.list().is_some_and(|l| l.loaded);
                self.load_list(if same { self.list().map_or(0, |l| l.page) } else { 0 }, has);
                if let Some(l) = self.acct_mut().and_then(|a| a.lists.get_mut(&Folder::Inbox)) {
                    let _ = l;
                }
            }
            Act::Switch(i) => self.switch(i),
            Act::Modify { ids, add, remove, toast, drop, undo } => self.modify(ids, add, remove, toast, drop, undo),
            Act::Trash(ids) => self.trash(ids, false),
            Act::Untrash(ids) => {
                let n = ids.len();
                self.modify(ids.clone(), vec![], vec![], Some(format!("{n} conversation{} moved to Inbox.", if n == 1 { "" } else { "s" })), true, false);
                self.trash(ids, true);
            }
            Act::DeleteForever(ids) => {
                let folder = self.folder.clone();
                self.after_leaving(&ids);
                if let Some(a) = self.acct_mut() {
                    a.drop_from(&folder, &ids);
                }
                let n = ids.len();
                self.toast(format!("{n} conversation{} deleted forever.", if n == 1 { "" } else { "s" }), None);
                if !self.demo {
                    if let Some(a) = self.acct() {
                        if let Some(api) = a.api.clone() {
                            let email = a.info.email.clone();
                            self.hub.run(move || Ev::Done { acct: email, what: "delete".into(), res: api.delete_threads(&ids) });
                        }
                    }
                }
            }
            Act::EmptyFolder(label) => {
                let Some(a) = self.acct() else { return };
                let email = a.info.email.clone();
                if let Some(l) = self.acct_mut().and_then(|a| a.lists.get_mut(&Folder::Label(label.clone()))) {
                    l.threads.clear();
                    l.est = 0;
                }
                if self.demo {
                    return;
                }
                let Some(api) = self.acct().and_then(|a| a.api.clone()) else { return };
                self.toast(format!("Emptying {}…", system_name(&label).unwrap_or("")), None);
                self.hub.run(move || {
                    let res = api.all_thread_ids(&[label.as_str()], "").and_then(|ids| api.delete_threads(&ids));
                    Ev::Done { acct: email, what: "empty the folder".into(), res }
                });
            }
            Act::Page(d) => {
                let page = self.list().map_or(0, |l| l.page);
                let can_next = self.list().is_some_and(|l| l.next.is_some());
                let np = if d > 0 && can_next { page + 1 } else if d < 0 && page > 0 { page - 1 } else { return };
                self.selected.clear();
                self.cursor = None;
                self.list_scroll_top = true;
                self.load_list(np, false);
            }
            Act::Refresh => {
                let page = self.list().map_or(0, |l| l.page);
                self.load_list(page, false);
                self.load_labels(self.cur);
                if !self.demo {
                    self.poll(self.cur);
                }
            }
            Act::Reply(msg_id, kind) => {
                let Some(a) = self.acct() else { return };
                let Some(m) = self.open.as_ref().and_then(|o| a.threads.get(o)).and_then(|t| t.messages.iter().find(|m| m.id == msg_id)).cloned() else { return };
                let info = a.info.clone();
                let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
                let mut c = Compose::reply(self.next_id, &info, &m, kind, &sig);
                self.next_id += 1;
                // forwarded attachments
                if kind == Kind::Forward {
                    for att in m.attachments.iter().filter(|a| !a.inline) {
                        c.files.push((att.filename.clone(), att.mime.clone(), att.data.clone().unwrap_or_default()));
                        if att.data.is_none() && !self.demo {
                            c.missing.push((m.id.clone(), att.id.clone(), att.filename.clone()));
                        }
                    }
                }
                // one inline reply at a time in the open conversation
                self.composes.retain(|x| !(x.inline && x.is_blank()));
                if let Some(x) = self.composes.iter_mut().find(|x| x.inline) {
                    x.inline = false;
                }
                self.composes.push(c);
            }
            Act::EditDraft(thread) => {
                self.open_thread(&thread);
            }
            Act::SignIn => self.start_sign_in(),
            Act::SignOut(i) => self.sign_out(i),
            Act::Search(q) => {
                let q = q.trim().to_string();
                if q.is_empty() {
                    self.act(Act::Go(crate::mail::HOME));
                } else {
                    self.search = q.clone();
                    self.act(Act::Go(Folder::Search(q)));
                }
            }
            Act::Link(url) => {
                if let Some(rest) = url.strip_prefix("mailto:") {
                    let info = self.acct().map(|a| a.info.clone()).unwrap_or_default();
                    let c = Compose::mailto(self.next_id, &info, rest);
                    self.next_id += 1;
                    self.composes.push(c);
                } else if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("www.") {
                    let u = if url.starts_with("www.") { format!("https://{url}") } else { url };
                    let _ = open::that_detached(u);
                }
            }
            Act::Download { msg, att, open } => {
                let Some(a) = self.acct() else { return };
                let Some(m) = a.threads.values().flat_map(|t| t.messages.iter()).find(|m| m.id == msg) else { return };
                let Some(at) = m.attachments.get(att).cloned() else { return };
                let purpose = if open { Purpose::Open(at.filename.clone()) } else { Purpose::Save(crate::sys::download_path(&at.filename)) };
                if let Some(d) = at.data.clone() {
                    self.hub.send_now(Ev::Bytes { acct: self.me(), key: String::new(), res: Ok(d), purpose });
                } else {
                    self.fetch_bytes(&msg, &at.id, String::new(), purpose);
                }
            }
            Act::ShowOriginal(msg) => {
                let Some(a) = self.acct() else { return };
                let Some(api) = a.api.clone() else { return };
                let email = a.info.email.clone();
                self.hub.run(move || {
                    let res = api.raw(&msg);
                    Ev::Bytes { acct: email, key: String::new(), res, purpose: Purpose::Open(format!("{msg}.eml.txt")) }
                });
            }
            Act::Neighbor(d) => {
                let Some(o) = self.open.clone() else { return };
                let ids = self.thread_ids_in_view();
                if let Some(p) = ids.iter().position(|x| *x == o) {
                    let np = p as i64 + d as i64;
                    if np >= 0 && (np as usize) < ids.len() {
                        let id = ids[np as usize].clone();
                        self.cursor = Some(np as usize);
                        self.open_thread(&id);
                    }
                }
            }
            Act::Undo(id) => self.undo(id),
            Act::NewLabel(name, apply) => {
                let Some(a) = self.acct() else { return };
                let email = a.info.email.clone();
                if self.demo {
                    let l = Label { id: format!("Label_{}", self.next_id), name: name.clone(), list_visibility: "labelShow".into(), ..Default::default() };
                    self.next_id += 1;
                    self.hub.send_now(Ev::NewLabel { acct: email, res: Ok(l), apply_to: apply });
                    return;
                }
                let Some(api) = a.api.clone() else { return };
                self.hub.run(move || Ev::NewLabel { acct: email, res: api.create_label(&name), apply_to: apply });
            }
            Act::SelectAllMatching => {
                let Some(a) = self.acct() else { return };
                let email = a.info.email.clone();
                if self.demo {
                    let ids = self.thread_ids_in_view();
                    self.hub.send_now(Ev::AllIds { acct: email, res: Ok(ids) });
                    return;
                }
                let Some(api) = a.api.clone() else { return };
                let (labels, q) = self.folder.query(self.tabs_on());
                self.hub.run(move || {
                    let l: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                    Ev::AllIds { acct: email, res: api.all_thread_ids(&l, &q) }
                });
            }
            Act::MarkAllRead => {
                let ids: Vec<String> = self.list().map(|l| l.threads.iter().filter(|t| t.unread()).map(|t| t.id.clone()).collect()).unwrap_or_default();
                self.modify(ids, vec![], vec![UNREAD.into()], None, false, false);
            }
            Act::Settings => {
                self.page = Page::Settings;
                self.open = None;
            }
            Act::ComposeNew => {
                let Some(info) = self.acct().map(|a| a.info.clone()) else { return };
                if self.composes.iter().filter(|c| !c.inline).count() >= 3 {
                    self.toast("Close a message window first.", None);
                    return;
                }
                let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
                let c = Compose::new(self.next_id, &info, &sig);
                self.next_id += 1;
                self.composes.push(c);
            }
            Act::AllowImages(msg) => {
                self.allow_images.insert(msg);
            }
        }
    }

    /// A toast click asked to open a conversation (gmailrs:open link, see main.rs).
    pub fn check_open_request(&mut self) {
        let path = config::data_dir().join("open.json");
        let Ok(t) = std::fs::read_to_string(&path) else { return };
        let _ = std::fs::remove_file(&path);
        let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
        let acct = v.get("account").and_then(|x| x.as_str()).unwrap_or("");
        let thread = v.get("thread").and_then(|x| x.as_str()).unwrap_or("");
        if let Some(i) = self.idx_of(acct) {
            if i != self.cur {
                self.switch(i);
            }
        }
        if !thread.is_empty() {
            self.acts.push(Act::Open(thread.to_string()));
        }
    }

    // ------------------------------------------------------------------ sending

    pub fn send(&mut self, mut c: Compose) {
        let t = now(&self.ctx);
        let delay = self.s.undo_send.min(30) as f64;
        c.inline = false;
        let id = c.id;
        let toast = self.next_id;
        self.next_id += 1;
        self.toasts.retain(|x| !matches!(x.undo, Some(UndoKind::Send(_))));
        self.toasts.push(Toast { id: toast, text: if delay > 0.0 { "Sending…".into() } else { "Sending…".into() }, until: t + delay + 0.5, undo: (delay > 0.0).then_some(UndoKind::Send(id)), view: None });
        self.sends.push(PendingSend { at: t + delay, compose: c, toast });
        self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay.max(0.05)));
    }

    fn flush_sends(&mut self) {
        let t = now(&self.ctx);
        let due: Vec<PendingSend> = {
            let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.sends).into_iter().partition(|s| s.at <= t);
            self.sends = keep;
            due
        };
        for p in due {
            self.toasts.retain(|x| x.id != p.toast);
            let c = p.compose;
            let Some(idx) = self.idx_of(&c.from.email) else { continue };
            if self.demo {
                self.hub.send_now(Ev::Sent { acct: c.from.email.clone(), res: Ok(c.thread.clone().unwrap_or_default()) });
                continue;
            }
            let Some(api) = self.accts[idx].api.clone() else { continue };
            let email = c.from.email.clone();
            self.hub.run(move || {
                let mut c = c;
                // forwarded attachments we haven't downloaded yet
                for (msg, att, name) in std::mem::take(&mut c.missing) {
                    if let Ok(bytes) = api.attachment(&msg, &att) {
                        if let Some(f) = c.files.iter_mut().find(|f| f.0 == name && f.2.is_empty()) {
                            f.2 = bytes;
                        }
                    }
                }
                c.files.retain(|f| !f.2.is_empty());
                let raw = crate::mime::build(&c.outgoing());
                let res = match api.send(&raw, c.thread.as_deref()) {
                    Ok(_) => {
                        if let Some(d) = &c.draft_id {
                            let _ = api.delete_draft(d);
                        }
                        Ok(c.thread.clone().unwrap_or_default())
                    }
                    Err(e) => Err((e, Box::new(c))),
                };
                Ev::Sent { acct: email, res }
            });
        }
        if let Some(next) = self.sends.iter().map(|s| s.at).reduce(f64::min) {
            self.ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - t).max(0.05)));
        }
    }

    /// Saves drafts of compose windows a moment after typing stops.
    fn autosave(&mut self) {
        let t = now(&self.ctx);
        let mut jobs = vec![];
        for c in &mut self.composes {
            if let Some(since) = c.dirty_since {
                if t - since > 2.5 && !c.saving && !c.is_blank() {
                    c.dirty_since = None;
                    c.saving = true;
                    c.saved_note = "Saving…".into();
                    jobs.push((c.id, c.from.email.clone(), c.draft_id.clone(), crate::mime::build(&c.outgoing()), c.thread.clone()));
                } else if !c.saving {
                    self.ctx.request_repaint_after(std::time::Duration::from_millis(600));
                }
            }
        }
        for (id, email, draft, raw, thread) in jobs {
            if self.demo {
                self.hub.send_now(Ev::Draft { acct: email, compose: id, res: Ok("demo".into()) });
                continue;
            }
            let Some(api) = self.idx_of(&email).and_then(|i| self.accts[i].api.clone()) else { continue };
            self.hub.run(move || Ev::Draft { acct: email, compose: id, res: api.save_draft(draft.as_deref(), &raw, thread.as_deref()) });
        }
    }

    pub fn discard(&mut self, id: u64) {
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        let c = self.composes.remove(p);
        if let Some(d) = c.draft_id {
            if let Some(api) = self.idx_of(&c.from.email).and_then(|i| self.accts[i].api.clone()) {
                std::thread::spawn(move || {
                    let _ = api.delete_draft(&d);
                });
            }
            self.toast("Draft discarded.", None);
        }
    }

    // ------------------------------------------------------------------ keyboard

    fn keys(&mut self) {
        let ctx = self.ctx.clone();
        if ctx.text_edit_focused() || self.popup.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                if self.popup.is_some() {
                    self.popup = None;
                } else {
                    ctx.memory_mut(|m| {
                        if let Some(f) = m.focused() {
                            m.surrender_focus(f)
                        }
                    });
                }
            }
            return;
        }
        use egui::Key;
        let t = now(&ctx);
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = e else {
                if let egui::Event::Text(s) = &e {
                    match s.as_str() {
                        "#" => {
                            let ids = self.targets();
                            if self.folder.is_trash_or_spam() {
                                self.acts.push(Act::DeleteForever(ids));
                            } else {
                                self.acts.push(Act::Trash(ids));
                            }
                        }
                        "!" => {
                            let ids = self.targets();
                            self.acts.push(Act::Modify { ids, add: vec![SPAM.into()], remove: vec![INBOX.into()], toast: Some("Reported as spam.".into()), drop: true, undo: true });
                        }
                        "?" => self.popup = Some(Popup::Help),
                        "/" => self.focus_search = true,
                        _ => {}
                    }
                }
                continue;
            };
            let g = self.key_g.take().filter(|at| t - at < 1.5).is_some();
            if g {
                let f = match key {
                    Key::I => Some(Folder::Inbox),
                    Key::S => Some(Folder::Label(STARRED.into())),
                    Key::T => Some(Folder::Label(SENT.into())),
                    Key::D => Some(Folder::Label(DRAFT.into())),
                    Key::A => Some(Folder::All),
                    _ => None,
                };
                if let Some(f) = f {
                    self.acts.push(Act::Go(f));
                }
                continue;
            }
            if modifiers.ctrl && !modifiers.shift {
                // Ctrl+1..9: switch account
                let n = match key {
                    Key::Num1 => Some(0),
                    Key::Num2 => Some(1),
                    Key::Num3 => Some(2),
                    Key::Num4 => Some(3),
                    Key::Num5 => Some(4),
                    Key::Num6 => Some(5),
                    Key::Num7 => Some(6),
                    Key::Num8 => Some(7),
                    Key::Num9 => Some(8),
                    _ => None,
                };
                if let Some(n) = n {
                    if n < self.accts.len() {
                        self.acts.push(Act::Switch(n));
                    }
                }
                if key == Key::R {
                    self.acts.push(Act::Refresh);
                }
                continue;
            }
            if modifiers.ctrl || modifiers.alt {
                continue;
            }
            let n = self.list().map_or(0, |l| l.threads.len());
            match key {
                Key::G => self.key_g = Some(t),
                Key::C if !modifiers.shift => self.acts.push(Act::ComposeNew),
                Key::J | Key::K if !modifiers.shift => {
                    let d: i32 = if key == Key::J { 1 } else { -1 };
                    if self.open.is_some() {
                        self.acts.push(Act::Neighbor(d));
                    } else if n > 0 {
                        let c = self.cursor.map_or(0, |c| (c as i32 + d).clamp(0, n as i32 - 1) as usize);
                        self.cursor = Some(c);
                    }
                }
                Key::N | Key::P if self.open.is_some() => {
                    // next/previous message inside the conversation: not tracked separately
                }
                Key::O | Key::Enter if self.open.is_none() => {
                    if let Some(id) = self.cursor.and_then(|c| self.list().and_then(|l| l.threads.get(c)).map(|t| t.id.clone())) {
                        self.acts.push(Act::Open(id));
                    }
                }
                Key::U | Key::Escape if !modifiers.shift => {
                    if self.open.is_some() {
                        self.acts.push(Act::CloseThread);
                    } else if self.page == Page::Settings {
                        self.page = Page::Mail;
                    } else if key == Key::Escape {
                        self.selected.clear();
                        self.account_menu = false;
                    }
                }
                Key::E | Key::Y => {
                    let ids = self.targets();
                    if let Some(home) = self.folder.home_label().map(String::from) {
                        let n = ids.len();
                        let text = if n == 1 { "Conversation archived.".to_string() } else { format!("{n} conversations archived.") };
                        self.acts.push(Act::Modify { ids, add: vec![], remove: vec![home], toast: Some(text), drop: true, undo: true });
                    }
                }
                Key::Delete => {
                    let ids = self.targets();
                    self.acts.push(Act::Trash(ids));
                }
                Key::S if !modifiers.shift => {
                    let ids = self.targets();
                    let starred = ids.first().is_some_and(|id| self.is_starred(id));
                    self.acts.push(Act::Modify { ids, add: if starred { vec![] } else { vec![STARRED.into()] }, remove: if starred { vec![STARRED.into()] } else { vec![] }, toast: None, drop: false, undo: false });
                }
                Key::X => {
                    if let Some(id) = self.cursor.and_then(|c| self.list().and_then(|l| l.threads.get(c)).map(|t| t.id.clone())) {
                        if !self.selected.remove(&id) {
                            self.selected.insert(id);
                        }
                    }
                }
                Key::I if modifiers.shift => {
                    let ids = self.targets();
                    self.acts.push(Act::Modify { ids, add: vec![], remove: vec![UNREAD.into()], toast: None, drop: false, undo: false });
                }
                Key::U if modifiers.shift => {
                    let ids = self.targets();
                    self.acts.push(Act::Modify { ids, add: vec![UNREAD.into()], remove: vec![], toast: None, drop: false, undo: false });
                    self.acts.push(Act::CloseThread);
                }
                Key::R | Key::A | Key::F if self.open.is_some() => {
                    let last = self.open.as_ref().and_then(|o| self.acct().and_then(|a| a.threads.get(o))).and_then(|t| t.messages.iter().rev().find(|m| !m.has(DRAFT))).map(|m| m.id.clone());
                    if let Some(m) = last {
                        let k = match key {
                            Key::R => Kind::Reply,
                            Key::A => Kind::ReplyAll,
                            _ => Kind::Forward,
                        };
                        self.acts.push(Act::Reply(m, k));
                    }
                }
                Key::Z => {
                    if let Some(t) = self.toasts.iter().rev().find(|t| t.undo.is_some()) {
                        self.acts.push(Act::Undo(t.id));
                    }
                }
                Key::L if !modifiers.shift => {
                    let ids = self.targets();
                    if !ids.is_empty() {
                        self.popup = Some(Popup::Labels { ids, filter: String::new(), checked: HashMap::new(), mv: false });
                    }
                }
                Key::V => {
                    let ids = self.targets();
                    if !ids.is_empty() {
                        self.popup = Some(Popup::Labels { ids, filter: String::new(), checked: HashMap::new(), mv: true });
                    }
                }
                Key::Plus | Key::Equals => {
                    let ids = self.targets();
                    self.acts.push(Act::Modify { ids, add: vec![IMPORTANT.into()], remove: vec![], toast: Some("Marked as important.".into()), drop: false, undo: false });
                }
                Key::Minus => {
                    let ids = self.targets();
                    self.acts.push(Act::Modify { ids, add: vec![], remove: vec![IMPORTANT.into()], toast: Some("Marked as not important.".into()), drop: false, undo: false });
                }
                _ => {}
            }
        }
    }

    pub fn is_starred(&self, id: &str) -> bool {
        self.acct().is_some_and(|a| a.lists.values().flat_map(|l| l.threads.iter()).find(|t| t.id == id).map(|t| t.starred()).or_else(|| a.threads.get(id).map(|t| t.labels().iter().any(|l| l == STARRED))).unwrap_or(false))
    }

    fn update_title(&mut self) {
        let t = match self.acct() {
            None => "gmail-rs".to_string(),
            Some(a) => {
                let name = if self.page == Page::Settings { "Settings".to_string() } else { self.folder.title(&a.labels) };
                let unread = match &self.folder {
                    Folder::Inbox | Folder::Tab(_) => a.label_unread(INBOX),
                    Folder::Label(l) => a.label_unread(l),
                    _ => 0,
                };
                let open_subject = self.open.as_ref().and_then(|o| a.threads.get(o)).map(|t| if t.subject.is_empty() { "(no subject)".to_string() } else { t.subject.clone() });
                match open_subject {
                    Some(s) => format!("{s} - {} - gmail-rs", a.info.email),
                    None if unread > 0 => format!("{name} ({unread}) - {} - gmail-rs", a.info.email),
                    None => format!("{name} - {} - gmail-rs", a.info.email),
                }
            }
        };
        if t != self.title {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(t.clone()));
            self.title = t;
        }
    }
}

fn short_sender(m: &MsgMeta) -> String {
    if m.from_name.is_empty() { m.from_email.split('@').next().unwrap_or("").to_string() } else { m.from_name.clone() }
}

impl crate::backend::App for App {
    fn logic(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.hub.rx.try_recv() {
            self.handle(ev);
        }
        self.images.tick();
        let t = now(ctx);
        if self.first_frame {
            self.first_frame = false;
            if !self.demo {
                crate::sys::remember_window();
            }
            if !self.accts.is_empty() {
                let cur = self.cur;
                self.switch(cur);
                for i in 0..self.accts.len() {
                    if i != cur {
                        self.load_labels(i);
                    }
                }
                if let Ok(f) = std::env::var("GM_TEST_FOLDER") {
                    if f != "inbox" && f != "settings" {
                        let folder = self.folder.clone();
                        self.folder = Folder::Inbox;
                        self.acts.push(Act::Go(folder));
                    }
                }
            }
        }
        // a notification click (another process) leaves a request and wakes this window
        if t - self.last_open_check > 0.5 || config::data_dir().join("open.json").exists() {
            self.last_open_check = t;
            self.check_open_request();
        }
        if !self.demo && !self.accts.is_empty() {
            // the shown account: changes every 20 s; the others' unread counts every minute
            if let Some(a) = self.accts.get(self.cur) {
                if t - a.last_poll > 20.0 && !a.polling && a.api.is_some() {
                    let c = self.cur;
                    self.poll(c);
                }
            }
            if t - self.last_poll_others > 60.0 {
                self.last_poll_others = t;
                for i in 0..self.accts.len() {
                    if i != self.cur {
                        self.poll_unread(i);
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(20));
        }
        self.flush_sends();
        self.autosave();
        self.toasts.retain(|x| x.until > t || self.sends.iter().any(|s| s.toast == x.id));
        if let Some(next) = self.toasts.iter().map(|x| x.until).reduce(f64::min) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - t).max(0.05)));
        }
        self.apply();
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.pal = theme::pal(ctx.global_style().visuals.dark_mode);
        self.hover_link = None;
        if self.accts.is_empty() {
            self.welcome_ui(ui);
        } else {
            self.keys();
            self.main_ui(ui);
        }
        self.toasts_ui(&ctx);
        self.popup_ui(&ctx);
        self.apply();
        self.update_title();
    }

    fn on_exit(&mut self) {
        // send what's waiting now rather than dropping it
        for p in &mut self.sends {
            p.at = 0.0;
        }
        if !self.sends.is_empty() {
            let pending = std::mem::take(&mut self.sends);
            for p in pending {
                let c = p.compose;
                if let Some(api) = self.idx_of(&c.from.email).and_then(|i| self.accts[i].api.clone()) {
                    let raw = crate::mime::build(&c.outgoing());
                    let _ = api.send(&raw, c.thread.as_deref());
                }
            }
        }
        for a in &self.accts {
            mail::save_cache(a);
        }
        self.s.save();
    }
}
