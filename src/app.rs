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
    /// open a conversation and answer its last message
    OpenReply(String, Kind),
    /// take out of the inbox
    Archive(Vec<String>),
    /// send the message being written with this id (it was checked already)
    SendNow(u64),
    EditDraft(String),
    SignIn,
    SignOut(usize),
    Search(String),
    Link(String),
    Download { msg: String, att: usize, open: bool },
    /// every attachment of a message into Downloads
    DownloadAll(String),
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
    Toast(String),
    /// a label of the shown account: new name (sublabels follow), color (background, text),
    /// list visibility (labelShow / labelShowIfUnread / labelHide)
    EditLabel { id: String, name: Option<String>, color: Option<(String, String)>, show: Option<String> },
    DeleteLabel(String),
}

#[derive(Clone)]
pub enum UndoKind {
    Labels { acct: String, ids: Vec<String>, add: Vec<String>, remove: Vec<String>, folder: Folder, rows: Vec<(usize, ThreadSummary)> },
    Untrash { acct: String, ids: Vec<String>, folder: Folder, rows: Vec<(usize, ThreadSummary)> },
    Send(u64),
    Discard(Box<Compose>),
    /// the same change in several accounts (from the combined inbox)
    Many(Vec<UndoKind>),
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
    Confirm { text: String, ok: String, act: Act },
    /// the link dialog of the message being written with this id
    Link { compose: u64, sel: (usize, usize), text: String, url: String, first: bool },
    Help,
    /// renaming a label
    EditLabel { id: String, name: String },
    /// "Unsubscribe from …?": the sender's name, the account the mail came to, and its links
    Unsubscribe { who: String, acct: String, http: Option<String>, mailto: Option<String>, one_click: bool },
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
    /// scroll the list so the cursor's row can be seen
    pub show_cursor: bool,
    /// where Shift+click selects from
    pub anchor: Option<usize>,
    /// how far the open conversation should scroll (arrow and page keys)
    pub reader_scroll: f32,
    /// ... and the list
    pub list_scroll: f32,
    /// the combined inbox: the page shown, which account each row is from, and the account to
    /// go back to when a conversation opened from it is closed
    pub merged: List,
    pub merged_from: Vec<usize>,
    pub home_cur: usize,
    /// answer this conversation's last message once it's loaded
    pub reply_when_open: Option<(String, Kind)>,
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
    pub bodies: HashMap<String, crate::layout::Body>,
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
    /// the list under the search box (recent searches, people) and its highlighted row
    pub search_menu: bool,
    pub search_pick: Option<usize>,
    pub search_menu_rect: Option<egui::Rect>,
    /// conversations being dragged from the list onto a folder or label on the left
    pub dragging: Option<Vec<String>>,
    /// the conversation closed last (the mouse's forward button opens it again)
    pub last_closed: Option<String>,
    /// "Download all": files still to come, how many there were, the last one saved
    pub saving_all: (usize, usize, Option<std::path::PathBuf>),
    /// the message `n` / `p` are at in the open conversation, and one to scroll to
    pub msg_focus: Option<usize>,
    pub scroll_to_msg: Option<String>,
}

pub fn now(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        let demo = std::env::args().any(|a| a == "--demo") || std::env::var_os("GM_DEMO").is_some();
        theme::setup_fonts(ctx);
        crate::images::prune_cache();
        let mut s = Settings::load();
        if demo {
            s.accounts = crate::demo::accounts();
            s.active = s.accounts[0].email.clone();
            if let Ok(t) = std::env::var("GM_DEMO_THEME") {
                s.theme = if t == "dark" { ThemePref::Dark } else { ThemePref::Light };
            }
        }
        if demo {
            if let Ok(c) = std::env::var("GM_DEMO_COLORS") {
                s.colors = c;
            }
        }
        theme::setup_style(ctx, &s.colors);
        ctx.set_zoom_factor(if s.zoom.is_finite() { s.zoom.clamp(0.5, 3.0) } else { 1.0 });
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
            pal: theme::pal(false, "default"),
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
            show_cursor: false,
            anchor: None,
            reader_scroll: 0.0,
            list_scroll: 0.0,
            merged: List::default(),
            merged_from: vec![],
            home_cur: cur,
            reply_when_open: None,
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
            search_menu: false,
            search_pick: None,
            search_menu_rect: None,
            dragging: None,
            msg_focus: None,
            scroll_to_msg: None,
            saving_all: (0, 0, None),
            last_closed: None,
            s,
        };
        if cfg!(not(test)) && !app.demo && !app.accts.is_empty() {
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
        // messages that weren't saved or sent when the app last closed
        let left = crate::compose::keep::load();
        let n = left.len();
        for mut c in left {
            if app.idx_of(&c.from.email).is_none() {
                continue; // that account is signed out; it stays on disk for when it's back
            }
            c.id = app.next_id;
            app.next_id += 1;
            c.inline = false;
            c.closing = false;
            c.saving = false;
            c.minimized = n > 2;
            c.focus = 0;
            c.saved_note = "Restored".into();
            c.kept = true;
            c.dirty_since = Some(0.0);
            let id = c.id;
            app.composes.push(c);
            app.fetch_missing(id);
        }
        match app.composes.len() {
            0 => {}
            1 => {
                app.toast("A message wasn't sent or saved last time. Here it is again.", None);
            }
            n => {
                app.toast(format!("{n} messages weren't sent or saved last time. Here they are again."), None);
            }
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
        if self.folder.is_unified() {
            return Some(&self.merged);
        }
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
        // pick up a new name or profile picture: at start, then every few hours
        let t = now(&self.ctx);
        if a.profile_checked == 0.0 || t - a.profile_checked > 6.0 * 3600.0 {
            self.accts[idx].profile_checked = t;
            let (api, e) = (api.clone(), email.clone());
            self.hub.run(move || Ev::Profile { acct: e, res: api.token().and_then(|tok| crate::auth::user_info(&tok)) });
        }
        let a = &self.accts[idx];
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
        if self.folder.is_unified() {
            for i in 0..self.accts.len() {
                self.load_list_of(i, 0, quiet);
            }
            return;
        }
        self.load_list_of(self.cur, page, quiet);
    }

    /// ... in one account.
    fn load_list_of(&mut self, cur: usize, page: usize, quiet: bool) {
        let folder = self.folder.clone();
        let size = self.s.page_size.clamp(10, 100);
        let demo = self.demo;
        let Some(a) = self.accts.get_mut(cur) else { return };
        let tabs = self.s.tabs(&a.info.email) && !folder.is_unified();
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
        let Some(api) = a.api.clone() else {
            list.loading = false;
            list.error = Some(auth::REAUTH.into());
            return;
        };
        let token = list.tokens.get(page).cloned().flatten();
        self.hub.run(move || {
            let (labels, q) = folder.query(tabs);
            let l: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let res = api.threads(&l, &q, token.as_deref(), size);
            Ev::List { acct: email, folder, page, seq, res }
        });
    }

    /// The account a conversation in the current view belongs to.
    pub fn owner(&self, id: &str) -> usize {
        if self.folder.is_unified() {
            if let Some(p) = self.merged.threads.iter().position(|t| t.id == id) {
                return self.merged_from[p];
            }
            if self.open.as_deref() == Some(id) {
                return self.cur;
            }
            if let Some(i) = self.accts.iter().position(|a| a.lists.get(&self.folder).is_some_and(|l| l.threads.iter().any(|t| t.id == id))) {
                return i;
            }
        }
        self.cur
    }

    /// `ids` by account.
    pub fn by_owner(&self, ids: &[String]) -> Vec<(usize, Vec<String>)> {
        let mut v: Vec<(usize, Vec<String>)> = vec![];
        for id in ids {
            let o = self.owner(id);
            match v.iter_mut().find(|x| x.0 == o) {
                Some(x) => x.1.push(id.clone()),
                None => v.push((o, vec![id.clone()])),
            }
        }
        v
    }

    /// Does any of these conversations have the label?
    pub fn any_has(&self, ids: &[String], label: &str) -> bool {
        self.by_owner(ids).iter().any(|(i, ids)| {
            let Some(a) = self.accts.get(*i) else { return false };
            ids.iter().any(|id| match a.lists.values().flat_map(|l| l.threads.iter()).find(|t| t.id == *id) {
                Some(t) => t.has(label),
                None => a.threads.get(id).is_some_and(|t| t.labels().iter().any(|l| l == label)),
            })
        })
    }

    /// Puts the accounts' lists together into the page of the combined inbox on screen, newest
    /// first, and asks for more where an account's loaded mail doesn't reach back far enough.
    fn merge(&mut self) {
        if !self.folder.is_unified() {
            return;
        }
        // nothing open: back to the account the combined inbox was opened from
        if self.open.is_none() && self.home_cur < self.accts.len() {
            self.cur = self.home_cur;
        }
        let size = self.s.page_size.clamp(10, 100) as usize;
        let mut rows: Vec<(i64, usize, &ThreadSummary)> = vec![];
        // mail older than this may still have newer mail missing between it from some account
        let mut reach = i64::MIN;
        let mut open_ends: Vec<(i64, usize, usize, bool)> = vec![];
        let (mut loading, mut loaded, mut failed) = (false, false, vec![]);
        for (i, a) in self.accts.iter().enumerate() {
            let Some(l) = a.lists.get(&self.folder) else { continue };
            loading |= l.loading;
            loaded |= l.loaded;
            if l.error.is_some() {
                failed.push(a.info.email.clone());
            }
            rows.extend(l.threads.iter().map(|t| (t.date(), i, t)));
            if l.next.is_some() && l.error.is_none() {
                let oldest = l.threads.iter().map(|t| t.date()).min().unwrap_or(i64::MAX);
                reach = reach.max(oldest);
                open_ends.push((oldest, i, l.page, l.loading));
            }
        }
        rows.retain(|r| r.0 >= reach);
        rows.sort_by_key(|r| std::cmp::Reverse(r.0));
        let pages = rows.len().div_ceil(size).max(1);
        if open_ends.is_empty() {
            self.merged.page = self.merged.page.min(pages - 1);
        }
        let page = self.merged.page;
        let total = rows.len();
        let slice = &rows[(page * size).min(total)..((page + 1) * size).min(total)];
        let threads: Vec<ThreadSummary> = slice.iter().map(|r| r.2.clone()).collect();
        self.merged_from = slice.iter().map(|r| r.1).collect();
        let short = threads.len() < size;
        self.merged.threads = threads;
        self.merged.next = (total > (page + 1) * size || !open_ends.is_empty()).then(String::new);
        self.merged.est = if open_ends.is_empty() { total as u32 } else { 0 };
        self.merged.loading = loading;
        self.merged.loaded = loaded || !loading;
        self.merged.error = (!failed.is_empty()).then(|| format!("Couldn't load: {}", failed.join(", ")));
        if short {
            for (oldest, i, p, busy) in open_ends {
                if oldest == reach && !busy {
                    self.load_list_of(i, p + 1, true);
                    self.merged.loading = true;
                }
            }
        }
        let ids: HashSet<&String> = self.merged.threads.iter().map(|t| &t.id).collect();
        self.selected.retain(|id| ids.contains(id));
    }

    /// Looks up who an account has written to, for the suggestions in the To box. Once.
    fn learn_contacts(&mut self, email: &str) {
        let demo = self.demo;
        let Some(a) = self.accts.iter_mut().find(|a| a.info.email == email) else { return };
        if a.contacts_asked || demo {
            return;
        }
        let Some(api) = a.api.clone() else { return };
        a.contacts_asked = true;
        let acct = email.to_string();
        self.hub.run(move || Ev::Contacts { acct, threads: api.threads(&[SENT], "", None, 100).map(|r| r.0).unwrap_or_default() });
    }

    pub fn open_thread(&mut self, id: &str) {
        self.cur = self.owner(id);
        self.open = Some(id.to_string());
        self.thread_error = None;
        self.show_all_msgs = false;
        self.expanded.clear();
        self.msg_focus = None;
        self.scroll_to_msg = None;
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
        self.answer(ev);
        self.merge();
    }

    fn answer(&mut self, ev: Ev) {
        match ev {
            Ev::Nothing => {}
            Ev::Contacts { acct, threads } => {
                if let Some(i) = self.idx_of(&acct) {
                    if threads.is_empty() {
                        self.accts[i].contacts_asked = false; // offline perhaps: ask again later
                    }
                    self.accts[i].learn_from_list(&threads);
                    mail::save_cache(&self.accts[i]);
                }
            }
            Ev::Attached { compose, att, name, res } => {
                let Some(c) = self.composes.iter_mut().find(|c| c.id == compose) else { return };
                let Some(p) = c.missing.iter().position(|m| m.1 == att) else { return };
                match res {
                    Ok(b) => {
                        c.missing.remove(p);
                        c.got_file(&name, b);
                        c.kept = c.dirty_since.is_none();
                    }
                    Err(e) => {
                        c.closing = false; // it can't be saved without this file: show it again
                        self.toast(format!("Couldn't download \"{name}\": {e}. It's tried again when you send."), None);
                    }
                }
            }
            Ev::Profile { acct, res } => {
                let (Some(i), Ok(u)) = (self.idx_of(&acct), res) else { return };
                if !u.email.eq_ignore_ascii_case(&acct) {
                    return;
                }
                let info = &mut self.accts[i].info;
                let name = if u.name.is_empty() { info.name.clone() } else { u.name };
                if info.picture != u.picture || info.name != name {
                    info.picture = u.picture;
                    info.name = name;
                    let info = info.clone();
                    if let Some(x) = self.s.accounts.iter_mut().find(|x| x.email.eq_ignore_ascii_case(&acct)) {
                        *x = info;
                    }
                    self.s.save();
                }
            }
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
                    Ok((mut threads, next, est)) => {
                        // the combined inbox keeps every page it has loaded, in one long list
                        if folder.is_unified() {
                            let fresh: HashSet<String> = threads.iter().map(|t| t.id.clone()).collect();
                            let oldest = threads.iter().map(|t| t.date()).min().unwrap_or(i64::MAX);
                            let more = next.is_some();
                            let mut old = std::mem::take(&mut list.threads);
                            old.retain(|t| !fresh.contains(&t.id) && (page > 0 || more && t.date() < oldest));
                            if page > 0 {
                                old.append(&mut threads);
                                threads = old;
                            } else {
                                threads.append(&mut old);
                            }
                        }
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
                        a.error = None;
                        let seen = std::mem::take(&mut a.lists.get_mut(&folder).unwrap().threads);
                        a.learn_from_list(&seen);
                        a.lists.get_mut(&folder).unwrap().threads = seen;
                        if folder == crate::mail::HOME && page == 0 {
                            mail::save_cache(a);
                        }
                        if is_current && !folder.is_unified() {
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
                                    self.edit_draft(i, &m);
                                }
                            }
                        }
                        self.accts[i].cache_thread(t);
                        if i == self.cur && self.reply_when_open.as_ref().is_some_and(|r| r.0 == id) {
                            let (_, kind) = self.reply_when_open.take().unwrap();
                            self.reply_to_last(kind);
                        }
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
                            if self.folder.is_unified() {
                                self.load_list_of(i, 0, true);
                            }
                            if i == self.cur {
                                if !self.folder.is_unified() {
                                    let page = self.list().map_or(0, |l| l.page);
                                    self.load_list(page, true);
                                }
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
            Ev::Unsubscribed { who, url, ok } => {
                if ok {
                    self.toast(format!("Unsubscribed from {who}. It can take a few days for their mail to stop."), None);
                } else {
                    self.toast(format!("{who} didn't take the request. Their page is open in your browser to finish there."), None);
                    crate::sys::launch(url);
                }
            }
            Ev::Done { acct, what, res } => {
                if let Err(e) = res {
                    self.toast(format!("Couldn't {what}: {e}"), None);
                    if let Some(i) = self.idx_of(&acct) {
                        if what.contains("label") {
                            self.load_labels(i); // undo what was changed here already
                        }
                        self.account_error(i, e);
                        if self.folder.is_unified() {
                            self.load_list_of(i, 0, true);
                        } else if i == self.cur {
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
            Ev::Sent { acct, key, res } => match res {
                Ok(id) => {
                    crate::compose::keep::remove(&key);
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
                    c.touch(now(&self.ctx));
                    self.composes.push(c);
                }
            },
            Ev::Draft { acct, compose, made, res } => {
                let t = now(&self.ctx);
                if let Some(c) = self.composes.iter_mut().find(|c| c.id == compose) {
                    c.saving = false;
                    match res {
                        Ok(id) => {
                            c.draft_id = Some(id);
                            if made {
                                c.saved_note = "Draft saved".into();
                                if c.dirty_since.is_none() {
                                    crate::compose::keep::remove(&c.key);
                                    c.kept = false;
                                }
                            }
                        }
                        Err(_) if !made => {}
                        Err(e) => {
                            // keep it open, with its copy on disk, and try again in a while
                            c.saved_note = format!("Couldn't save the draft, trying again: {e}");
                            c.dirty_since = Some(c.dirty_since.unwrap_or(t).max(t + 8.0));
                            if std::mem::take(&mut c.closing) {
                                self.toast(format!("Couldn't save the draft, so it stays open: {e}"), None);
                            }
                        }
                    }
                } else if let Some(p) = self.sends.iter_mut().find(|p| p.compose.id == compose) {
                    // "Send" was clicked while the draft was being saved: it goes when the mail does
                    p.compose.saving = false;
                    if let Ok(id) = res {
                        p.compose.draft_id = Some(id);
                    }
                } else if let (true, Ok(id)) = (made, res) {
                    // sent or discarded meanwhile: the draft is a leftover
                    if let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) {
                        self.hub.must(move || {
                            let _ = api.delete_draft(&id);
                            Ev::Nothing
                        });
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
                (res, Purpose::SaveSome(path)) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match res.and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                        Ok(()) => self.saving_all.2 = Some(path),
                        Err(e) => {
                            self.toast(format!("Couldn't save {name}: {e}"), None);
                        }
                    }
                    self.saving_all.0 = self.saving_all.0.saturating_sub(1);
                    if self.saving_all.0 == 0 {
                        if let Some(last) = self.saving_all.2.take() {
                            let n = self.saving_all.1;
                            self.toast(format!("Saved {n} attachments to Downloads"), None);
                            crate::sys::reveal(&last);
                        }
                    }
                }
                (Ok(b), Purpose::Open(name)) => {
                    let dir = std::env::temp_dir().join("gmail-rs");
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(crate::sys::safe_name(&name));
                    if std::fs::write(&path, b).is_ok() {
                        crate::sys::launch(&path);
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

    /// Opens a saved draft for editing.
    pub fn edit_draft(&mut self, i: usize, m: &Message) {
        let mut c = Compose::from_draft(self.next_id, &self.accts[i].info, m);
        self.next_id += 1;
        c.sig = self.s.signature.get(&c.from.email).cloned().unwrap_or_default();
        let id = c.id;
        if let Some(api) = self.accts[i].api.clone() {
            // no saving until its id is known, or there'd be two drafts
            c.saving = true;
            let (acct, msg) = (c.from.email.clone(), m.id.clone());
            self.hub.run(move || Ev::Draft { acct, compose: id, made: false, res: api.draft_for_message(&msg).and_then(|d| d.ok_or_else(|| "draft not found".to_string())) });
        }
        self.composes.push(c);
        self.fetch_missing(id);
    }

    /// Opens a "New message" window from the account on screen.
    pub fn new_message(&mut self) {
        let Some(info) = self.acct().map(|a| a.info.clone()) else { return };
        if self.composes.iter().filter(|c| !c.inline && !c.closing).count() >= 3 {
            self.toast("Close a message window first.", None);
            return;
        }
        let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
        let c = Compose::new(self.next_id, &info, &sig);
        self.next_id += 1;
        self.composes.push(c);
        self.learn_contacts(&info.email);
    }

    fn reply_to_last(&mut self, kind: Kind) {
        let last = self.open.as_ref().and_then(|o| self.acct().and_then(|a| a.threads.get(o))).and_then(|t| t.messages.iter().rev().find(|m| !m.has(DRAFT))).map(|m| m.id.clone());
        if let Some(m) = last {
            self.acts.push(Act::Reply(m, kind));
        }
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
        self.home_cur = idx;
        self.s.active = self.accts[idx].info.email.clone();
        self.s.save();
        self.folder = crate::mail::HOME;
        self.open = None;
        self.selected.clear();
        self.all_matching = false;
        self.cursor = None;
        self.anchor = None;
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
        let groups = self.by_owner(&ids);
        if drop {
            self.after_leaving(&ids);
        }
        let mut undos = vec![];
        for (i, ids) in groups {
            let Some(a) = self.accts.get_mut(i) else { continue };
            let email = a.info.email.clone();
            let rows: Vec<(usize, ThreadSummary)> = a.lists.get(&folder).map(|l| l.threads.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect()).unwrap_or_default();
            let add_r: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
            let rem_r: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
            a.apply_labels(&ids, &add_r, &rem_r);
            if drop {
                a.drop_from(&folder, &ids);
            }
            // out of the inbox: gone from every inbox list, whichever view it was done in
            if rem_r.contains(&INBOX) {
                for f in [Folder::Inbox, Folder::Unified(String::new()), Folder::Tab(CAT_PROMOTIONS.into()), Folder::Tab(CAT_SOCIAL.into()), Folder::Tab(CAT_UPDATES.into()), Folder::Tab(CAT_FORUMS.into())] {
                    if f != folder {
                        a.drop_from(&f, &ids);
                    }
                }
            }
            let api = a.api.clone();
            self.remember_mod(&email, &ids, &add, &remove);
            undos.push(UndoKind::Labels { acct: email.clone(), ids: ids.clone(), add: add.clone(), remove: remove.clone(), folder: folder.clone(), rows });
            if let (false, Some(api)) = (self.demo, api) {
                let (add, remove) = (add.clone(), remove.clone());
                self.hub.must(move || {
                    let a: Vec<&str> = add.iter().map(|s| s.as_str()).collect();
                    let r: Vec<&str> = remove.iter().map(|s| s.as_str()).collect();
                    Ev::Done { acct: email, what: "update the conversation".into(), res: api.modify_threads(&ids, &a, &r) }
                });
            }
        }
        for id in &ids {
            self.selected.remove(id);
        }
        if self.selected.is_empty() {
            self.all_matching = false;
        }
        if let Some(t) = toast {
            self.toast(t, undo.then_some(UndoKind::Many(undos)));
        }
    }

    /// Takes conversations out of the inbox. They stay in All Mail, searches and labels.
    fn archive(&mut self, ids: Vec<String>) {
        let ids: Vec<String> = ids.into_iter().filter(|id| self.any_has(std::slice::from_ref(id), INBOX)).collect();
        if ids.is_empty() {
            return;
        }
        let leaves = self.folder.home_label() == Some(INBOX);
        if !leaves {
            self.after_leaving(&ids);
        }
        let text = if ids.len() == 1 { "Conversation archived.".to_string() } else { format!("{} conversations archived.", ids.len()) };
        self.modify(ids, vec![], vec![INBOX.into()], Some(text), leaves, true);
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
        let groups = self.by_owner(&ids);
        if !undo_trash {
            self.after_leaving(&ids);
        }
        let home: Vec<String> = folder.home_label().map(|h| vec![h.to_string()]).unwrap_or_default();
        let mut undos = vec![];
        let n = ids.len();
        for id in &ids {
            self.selected.remove(id);
        }
        for (i, ids) in groups {
            let Some(a) = self.accts.get_mut(i) else { continue };
            let email = a.info.email.clone();
            let rows: Vec<(usize, ThreadSummary)> = a.lists.get(&folder).map(|l| l.threads.iter().enumerate().filter(|(_, t)| ids.contains(&t.id)).map(|(i, t)| (i, t.clone())).collect()).unwrap_or_default();
            if !undo_trash {
                let folders: Vec<Folder> = a.lists.keys().cloned().collect();
                for f in folders {
                    a.drop_from(&f, &ids);
                }
            }
            let api = a.api.clone();
            if undo_trash {
                self.remember_mod(&email, &ids, &home, &[TRASH.to_string()]);
            } else {
                self.remember_mod(&email, &ids, &[TRASH.to_string()], &home);
                undos.push(UndoKind::Untrash { acct: email.clone(), ids: ids.clone(), folder: folder.clone(), rows });
            }
            if let (false, Some(api)) = (self.demo, api) {
                self.hub.must(move || Ev::Done { acct: email, what: "move to Trash".into(), res: api.trash_threads(&ids, undo_trash) });
            }
        }
        if !undo_trash {
            let text = if n == 1 { "Conversation moved to Trash.".to_string() } else { format!("{n} conversations moved to Trash.") };
            self.toast(text, Some(UndoKind::Many(undos)));
        }
    }

    fn undo(&mut self, toast: u64) {
        let Some(pos) = self.toasts.iter().position(|t| t.id == toast) else { return };
        let t = self.toasts.remove(pos);
        match t.undo {
            Some(UndoKind::Many(v)) => v.into_iter().for_each(|u| self.undo_one(Some(u))),
            u => self.undo_one(u),
        }
    }

    fn undo_one(&mut self, u: Option<UndoKind>) {
        match u {
            Some(UndoKind::Many(_)) | None => {}
            Some(UndoKind::Discard(c)) => {
                let mut c = *c;
                c.touch(now(&self.ctx));
                self.composes.push(c);
                self.toast("Draft restored.", None);
            }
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
                        self.hub.must(move || {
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
                        self.hub.must(move || Ev::Done { acct, what: "undo".into(), res: api.trash_threads(&ids, true) });
                    }
                }
            }
            Some(UndoKind::Send(id)) => {
                if let Some(p) = self.sends.iter().position(|s| s.compose.id == id) {
                    let mut c = self.sends.remove(p).compose;
                    c.minimized = false;
                    c.touch(now(&self.ctx));
                    self.composes.push(c);
                    self.toast("Sending undone.", None);
                }
            }
        }
    }

    fn apply(&mut self) {
        let acts = std::mem::take(&mut self.acts);
        for a in acts {
            self.act(a);
        }
    }

    fn act(&mut self, a: Act) {
        self.do_act(a);
        self.merge();
    }

    fn do_act(&mut self, a: Act) {
        match a {
            Act::Archive(ids) => self.archive(ids),
            Act::SendNow(id) => {
                if let Some(p) = self.composes.iter().position(|c| c.id == id) {
                    let c = self.composes.remove(p);
                    crate::compose::keep::save(&c);
                    self.send(c);
                }
            }
            Act::OpenReply(id, kind) => {
                self.account_menu = false;
                self.reply_when_open = None;
                self.open_thread(&id);
                if self.acct().is_some_and(|a| a.threads.contains_key(&id)) {
                    self.reply_to_last(kind);
                } else {
                    self.reply_when_open = Some((id, kind));
                }
            }
            Act::Open(id) => {
                self.account_menu = false;
                self.reply_when_open = None;
                self.open_thread(&id);
            }
            Act::CloseThread => {
                self.last_closed = self.open.take();
            }
            Act::Go(f) => {
                self.page = Page::Mail;
                self.open = None;
                self.selected.clear();
                self.all_matching = false;
                self.cursor = None;
                self.anchor = None;
                if f.searched().is_none() {
                    self.search.clear();
                }
                let same = self.folder == f;
                if self.folder.is_unified() && self.home_cur < self.accts.len() {
                    self.cur = self.home_cur;
                }
                if f.is_unified() {
                    self.home_cur = self.cur;
                    if !same {
                        self.merged = List { loading: true, ..Default::default() };
                    }
                }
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
                let groups = self.by_owner(&ids);
                self.after_leaving(&ids);
                let n = ids.len();
                self.toast(format!("{n} conversation{} deleted forever.", if n == 1 { "" } else { "s" }), None);
                for (i, ids) in groups {
                    self.accts[i].drop_from(&folder, &ids);
                    if let (false, Some(api)) = (self.demo, self.accts[i].api.clone()) {
                        let email = self.accts[i].info.email.clone();
                        self.hub.must(move || Ev::Done { acct: email, what: "delete".into(), res: api.delete_threads(&ids) });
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
                self.anchor = None;
                self.list_scroll_top = true;
                if self.folder.is_unified() {
                    self.merged.page = np; // merge() loads what's missing
                } else {
                    self.load_list(np, false);
                }
            }
            Act::Refresh => {
                let page = self.list().map_or(0, |l| l.page);
                self.load_list(page, false);
                self.load_labels(self.cur);
                if !self.demo {
                    for i in 0..self.accts.len() {
                        if i == self.cur || self.folder.is_unified() {
                            self.poll(i);
                        }
                    }
                }
            }
            Act::Reply(msg_id, kind) => {
                let Some(a) = self.acct() else { return };
                let Some(m) = self.open.as_ref().and_then(|o| a.threads.get(o)).and_then(|t| t.messages.iter().find(|m| m.id == msg_id)).cloned() else { return };
                let info = a.info.clone();
                let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
                let mut c = Compose::reply(self.next_id, &info, &m, kind, &sig);
                self.next_id += 1;
                c.reveal = 4;
                let id = c.id;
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
                self.composes.retain(|x| !(x.inline && x.untouched()));
                if let Some(x) = self.composes.iter_mut().find(|x| x.inline) {
                    x.inline = false;
                }
                self.composes.push(c);
                self.fetch_missing(id);
                self.learn_contacts(&info.email);
            }
            Act::EditDraft(thread) => {
                self.open_thread(&thread);
            }
            Act::SignIn => self.start_sign_in(),
            Act::SignOut(i) => self.sign_out(i),
            Act::Search(q) => {
                let q = q.trim().to_string();
                if !q.is_empty() && !self.demo {
                    // for the list under the search box
                    self.s.recent_searches.retain(|r| *r != q);
                    self.s.recent_searches.insert(0, q.clone());
                    self.s.recent_searches.truncate(12);
                    self.s.save();
                } else if !q.is_empty() {
                    self.s.recent_searches.retain(|r| *r != q);
                    self.s.recent_searches.insert(0, q.clone());
                }
                self.search_menu = false;
                self.search_pick = None;
                if self.folder.is_unified() {
                    // from the combined inbox: search every account
                    self.search = q.clone();
                    self.act(Act::Go(Folder::Unified(q)));
                } else if q.is_empty() {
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
                    self.learn_contacts(&info.email);
                } else if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("www.") {
                    let u = if url.starts_with("www.") { format!("https://{url}") } else { url };
                    crate::sys::launch(u);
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
            Act::DownloadAll(msg) => {
                let Some(a) = self.acct() else { return };
                let Some(m) = a.threads.values().flat_map(|t| t.messages.iter()).find(|m| m.id == msg).cloned() else { return };
                let atts: Vec<Attachment> = m.attachments.iter().filter(|a| !a.inline).cloned().collect();
                // names picked up front: two files called image.png mustn't land on one path
                let mut taken: Vec<std::path::PathBuf> = vec![];
                self.saving_all = (self.saving_all.0 + atts.len(), atts.len(), None);
                for at in atts {
                    let mut p = crate::sys::download_path(&at.filename);
                    let mut k = 1;
                    while taken.contains(&p) {
                        let (stem, ext) = at.filename.rsplit_once('.').map_or((at.filename.clone(), String::new()), |(s, e)| (s.to_string(), format!(".{e}")));
                        p = crate::sys::download_path(&format!("{stem} ({k}){ext}"));
                        k += 1;
                    }
                    taken.push(p.clone());
                    let purpose = Purpose::SaveSome(p);
                    match at.data {
                        Some(d) => self.hub.send_now(Ev::Bytes { acct: self.me(), key: String::new(), res: Ok(d), purpose }),
                        None => self.fetch_bytes(&msg, &at.id, String::new(), purpose),
                    }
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
                        self.show_cursor = true;
                        self.open_thread(&id);
                    }
                }
            }
            Act::Undo(id) => self.undo(id),
            Act::NewLabel(name, apply) => {
                let Some(a) = self.accts.get(apply.first().map_or(self.cur, |id| self.owner(id))) else { return };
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
            Act::ComposeNew => self.new_message(),
            Act::AllowImages(msg) => {
                self.allow_images.insert(msg);
            }
            Act::Toast(t) => {
                self.toast(t, None);
            }
            Act::EditLabel { id, name, color, show } => {
                let demo = self.demo;
                let Some(a) = self.accts.get_mut(self.cur) else { return };
                let Some(l) = a.labels.iter_mut().find(|l| l.id == id) else { return };
                let old = l.name.clone();
                let mut body = serde_json::Map::new();
                if let Some(n) = &name {
                    l.name = n.clone();
                    body.insert("name".into(), n.clone().into());
                }
                if let Some((bg, fg)) = &color {
                    l.color = Some((bg.clone(), fg.clone()));
                    body.insert("color".into(), serde_json::json!({ "backgroundColor": bg, "textColor": fg }));
                }
                if let Some(v) = &show {
                    l.list_visibility = v.clone();
                    body.insert("labelListVisibility".into(), v.clone().into());
                }
                // sublabels are named after their parent ("Work/Clients"): they follow it
                let mut kids = vec![];
                if let Some(n) = &name {
                    let pre = format!("{old}/");
                    for k in a.labels.iter_mut().filter(|k| k.name.starts_with(&pre)) {
                        k.name = format!("{n}/{}", &k.name[pre.len()..]);
                        kids.push((k.id.clone(), k.name.clone()));
                    }
                }
                if demo {
                    return;
                }
                let Some(api) = a.api.clone() else { return };
                let email = a.info.email.clone();
                self.hub.run(move || {
                    let mut res = api.update_label(&id, &serde_json::Value::Object(body));
                    for (k, n) in kids {
                        if res.is_ok() {
                            res = api.update_label(&k, &serde_json::json!({ "name": n }));
                        }
                    }
                    Ev::Done { acct: email, what: "change the label".into(), res }
                });
            }
            Act::DeleteLabel(id) => {
                let demo = self.demo;
                if self.folder == Folder::Label(id.clone()) {
                    self.act(Act::Go(crate::mail::HOME));
                }
                let Some(a) = self.accts.get_mut(self.cur) else { return };
                let name = a.labels.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
                a.labels.retain(|l| l.id != id);
                for t in a.lists.values_mut().flat_map(|l| l.threads.iter_mut()) {
                    t.remove_label(&id);
                }
                let email = a.info.email.clone();
                let api = a.api.clone();
                self.toast(format!("Label \"{name}\" deleted."), None);
                if let (false, Some(api)) = (demo, api) {
                    self.hub.run(move || Ev::Done { acct: email, what: "delete the label".into(), res: api.delete_label(&id) });
                }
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
        c.closing = false;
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
            let Some(idx) = self.idx_of(&c.from.email) else {
                // signed out meanwhile: the copy on disk comes back with the account
                self.toast(format!("Not sent: {} is signed out.", c.from.email), None);
                continue;
            };
            let (email, key) = (c.from.email.clone(), c.key.clone());
            if self.demo {
                self.hub.send_now(Ev::Sent { acct: email, key, res: Ok(c.thread.clone().unwrap_or_default()) });
                continue;
            }
            let Some(api) = self.accts[idx].api.clone() else {
                self.hub.send_now(Ev::Sent { acct: email, key, res: Err(("please sign in to this account again first.".into(), Box::new(c))) });
                continue;
            };
            self.hub.must(move || {
                let mut c = c;
                let res = match crate::compose::deliver(&api, &mut c) {
                    Ok(()) => Ok(c.thread.clone().unwrap_or_default()),
                    Err(e) => Err((e, Box::new(c))),
                };
                Ev::Sent { acct: email, key, res }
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
                // a copy on disk first, then the draft in Gmail
                if !c.kept && !c.is_blank() && (t - since > 0.7 || c.closing) {
                    c.kept = true;
                    crate::compose::keep::save(c);
                }
                if c.is_blank() && c.draft_id.is_none() {
                    crate::compose::keep::remove(&c.key);
                    c.dirty_since = None;
                } else if t - since > 2.5 && !c.saving && c.missing.is_empty() {
                    c.dirty_since = None;
                    c.saving = true;
                    c.saved_note = "Saving…".into();
                    jobs.push((c.id, c.from.email.clone(), c.draft_id.clone(), crate::mime::build(&c.outgoing()), c.thread.clone()));
                } else if !c.saving {
                    self.ctx.request_repaint_after(std::time::Duration::from_millis(400));
                }
            }
        }
        for (id, email, draft, raw, thread) in jobs {
            if self.demo {
                self.hub.send_now(Ev::Draft { acct: email, compose: id, made: true, res: Ok("demo".into()) });
                continue;
            }
            let Some(api) = self.idx_of(&email).and_then(|i| self.accts[i].api.clone()) else {
                self.hub.send_now(Ev::Draft { acct: email, compose: id, made: true, res: Err("please sign in to this account again.".into()) });
                continue;
            };
            self.hub.must(move || Ev::Draft { acct: email, compose: id, made: true, res: api.save_draft(draft.as_deref(), &raw, thread.as_deref()) });
        }
    }

    pub fn discard(&mut self, id: u64) {
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        let mut c = self.composes.remove(p);
        crate::compose::keep::remove(&c.key);
        let blank = c.is_blank() && c.draft_id.is_none() || c.dirty_since.is_none() && c.draft_id.is_none() && !c.saving;
        if let Some(d) = c.draft_id.take() {
            if let Some(api) = self.idx_of(&c.from.email).and_then(|i| self.accts[i].api.clone()) {
                self.hub.must(move || {
                    let _ = api.delete_draft(&d);
                    Ev::Nothing
                });
            }
        }
        // nothing written: nothing to bring back
        if !blank {
            c.saving = false;
            c.closing = false;
            c.saved_note.clear();
            self.toast("Draft discarded.", Some(UndoKind::Discard(Box::new(c))));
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
            // the mouse's back and forward buttons, as in a browser
            if let egui::Event::PointerButton { button, pressed: true, .. } = &e {
                match button {
                    egui::PointerButton::Extra1 => self.go_back(),
                    egui::PointerButton::Extra2 => {
                        if let Some(id) = self.last_closed.clone().filter(|_| self.open.is_none() && self.page == Page::Mail) {
                            if self.thread_ids_in_view().contains(&id) {
                                self.acts.push(Act::Open(id));
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }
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
                        ";" if self.open.is_some() => self.expand_all(true),
                        ":" if self.open.is_some() => self.expand_all(false),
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
                    Key::U if self.accts.len() > 1 => Some(Folder::Unified(String::new())),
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
                match key {
                    Key::R => self.acts.push(Act::Refresh),
                    Key::N => self.acts.push(Act::ComposeNew),
                    // outside a text box Ctrl+Z takes back the last archive, delete, move…
                    Key::Z => {
                        if let Some(t) = self.toasts.iter().rev().find(|t| t.undo.is_some()) {
                            self.acts.push(Act::Undo(t.id));
                        }
                    }
                    _ => {}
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
                // in an open conversation the arrows scroll it; next to the list they go through it
                Key::ArrowDown | Key::ArrowUp if self.open.is_some() && !self.s.reading_pane => self.reader_scroll += if key == Key::ArrowDown { 80.0 } else { -80.0 },
                Key::PageDown | Key::PageUp | Key::Space | Key::Home | Key::End => {
                    let page = (ctx.content_rect().height() - 180.0).max(100.0);
                    let d = match key {
                        Key::PageDown => page,
                        Key::Space if !modifiers.shift => page,
                        Key::PageUp | Key::Space => -page,
                        Key::Home => -1e6,
                        _ => 1e6,
                    };
                    if self.open.is_some() {
                        self.reader_scroll += d;
                    } else if key != Key::Space {
                        self.list_scroll += d;
                    }
                }
                Key::J | Key::K | Key::ArrowDown | Key::ArrowUp if !modifiers.shift => {
                    let d: i32 = if matches!(key, Key::J | Key::ArrowDown) { 1 } else { -1 };
                    if self.page != Page::Mail {
                    } else if self.open.is_some() {
                        self.acts.push(Act::Neighbor(d));
                    } else if n > 0 {
                        let c = self.cursor.map_or(0, |c| (c as i32 + d).clamp(0, n as i32 - 1) as usize);
                        self.cursor = Some(c);
                        self.show_cursor = true;
                    }
                }
                // next / previous message inside the conversation: opened and scrolled to
                Key::N | Key::P if self.open.is_some() && !modifiers.shift => {
                    let msgs: Vec<String> = self.acct().and_then(|a| self.open.as_ref().and_then(|o| a.threads.get(o))).map(|t| t.messages.iter().map(|m| m.id.clone()).collect()).unwrap_or_default();
                    if !msgs.is_empty() {
                        let last = msgs.len() - 1;
                        let at = self.msg_focus.unwrap_or(last);
                        let to = if key == Key::N { (at + 1).min(last) } else { at.saturating_sub(1) };
                        let to = if self.msg_focus.is_none() && key == Key::N { last } else { to };
                        self.msg_focus = Some(to);
                        self.show_all_msgs = true;
                        self.expanded.insert(msgs[to].clone());
                        self.scroll_to_msg = Some(msgs[to].clone());
                    }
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
                Key::E => {
                    let ids = self.targets();
                    self.acts.push(Act::Archive(ids));
                }
                // out of the view it's in: the inbox, or a label
                Key::Y => {
                    let ids = self.targets();
                    match self.folder.home_label().filter(|h| *h != INBOX).map(String::from) {
                        Some(home) if !self.folder.is_trash_or_spam() => {
                            let name = self.acct().and_then(|a| a.labels.iter().find(|l| l.id == home)).map(|l| l.name.clone()).unwrap_or_default();
                            self.acts.push(Act::Modify { ids, add: vec![], remove: vec![home], toast: Some(format!("Removed from \"{name}\".")), drop: true, undo: true });
                        }
                        Some(_) => {}
                        None => self.acts.push(Act::Archive(ids)),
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
                        self.anchor = self.cursor;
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
                    self.reply_to_last(match key {
                        Key::R => Kind::Reply,
                        Key::A => Kind::ReplyAll,
                        _ => Kind::Forward,
                    });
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

    /// The mouse's back button: out of the conversation, Settings or the search.
    fn go_back(&mut self) {
        if self.open.is_some() {
            self.acts.push(Act::CloseThread);
        } else if self.page == Page::Settings {
            self.page = Page::Mail;
        } else if self.folder.searched().is_some() {
            self.search.clear();
            self.acts.push(Act::Go(if self.folder.is_unified() { Folder::Unified(String::new()) } else { crate::mail::HOME }));
        }
    }

    /// Opens (or folds) every message of the open conversation; the newest stays open.
    pub fn expand_all(&mut self, open: bool) {
        let msgs: Vec<String> = self.acct().and_then(|a| self.open.as_ref().and_then(|o| a.threads.get(o))).map(|t| t.messages.iter().map(|m| m.id.clone()).collect()).unwrap_or_default();
        if open {
            self.expanded.extend(msgs);
            self.show_all_msgs = true;
        } else {
            self.expanded.retain(|id| msgs.last() == Some(id));
            self.show_all_msgs = false;
        }
    }

    pub fn is_starred(&self, id: &str) -> bool {
        self.accts.get(self.owner(id)).is_some_and(|a| a.lists.values().flat_map(|l| l.threads.iter()).find(|t| t.id == id).map(|t| t.starred()).or_else(|| a.threads.get(id).map(|t| t.labels().iter().any(|l| l == STARRED))).unwrap_or(false))
    }

    /// Unread conversations in every account's inbox.
    pub fn inbox_unread(&self) -> u32 {
        self.accts.iter().map(|a| a.unread).sum()
    }

    fn update_title(&mut self) {
        let t = match self.acct() {
            None => "gmail-rs".to_string(),
            Some(a) => {
                let name = if self.page == Page::Settings { "Settings".to_string() } else { self.folder.title(&a.labels) };
                let unread = match &self.folder {
                    Folder::Inbox | Folder::Tab(_) => a.label_unread(INBOX),
                    Folder::Label(l) => a.label_unread(l),
                    Folder::Unified(q) if q.is_empty() => self.inbox_unread(),
                    _ => 0,
                };
                let open_subject = self.open.as_ref().and_then(|o| a.threads.get(o)).map(|t| if t.subject.is_empty() { "(no subject)".to_string() } else { t.subject.clone() });
                match open_subject {
                    Some(s) => format!("{s} - {} - gmail-rs", a.info.email),
                    None if self.folder.is_unified() => format!("{name}{} - gmail-rs", if unread > 0 { format!(" ({unread})") } else { String::new() }),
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
            // the shown account: changes every 10 s; the others' unread counts every minute
            // (with the combined inbox on screen every account is)
            for i in 0..self.accts.len() {
                let a = &self.accts[i];
                if (i == self.cur || self.folder.is_unified()) && t - a.last_poll > 10.0 && !a.polling && a.api.is_some() {
                    self.poll(i);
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
            ctx.request_repaint_after(std::time::Duration::from_secs(10));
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
        self.pal = theme::pal(ctx.global_style().visuals.dark_mode, &self.s.colors);
        crate::sys::title_bar(self.pal.dark, self.pal.bg, self.pal.text);
        // keep the zoom (also changed with Ctrl+plus / Ctrl+minus / Ctrl+0) for next time
        let z = ctx.zoom_factor();
        if (z - self.s.zoom).abs() > 0.001 {
            self.s.zoom = z;
            self.s.save();
        }
        self.hover_link = None;
        if self.accts.is_empty() {
            self.welcome_ui(ui);
        } else {
            self.keys();
            if self.popup.is_none() {
                self.dropped_and_pasted();
            }
            self.main_ui(ui);
            self.drag_ghost(&ctx);
        }
        self.toasts_ui(&ctx);
        self.popup_ui(&ctx);
        self.apply();
        self.update_title();
    }

    /// The window is gone by now (see backend.rs). Nothing the user wrote or did may be lost:
    /// finish what's on its way, send what was waiting out its "Undo" time, save open drafts.
    /// Whatever can't be done (offline, say) stays on disk and is there at the next start.
    fn on_exit(&mut self) {
        use crate::compose::{deliver, keep, store};
        use std::sync::atomic::Ordering::SeqCst;
        self.s.save();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let idle = self.hub.busy.load(SeqCst) == 0;
            while let Ok(ev) = self.hub.rx.try_recv() {
                self.answer(ev);
            }
            if idle || std::time::Instant::now() > end {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let mut todo: Vec<(Compose, bool)> = std::mem::take(&mut self.sends).into_iter().map(|p| (p.compose, true)).collect();
        for c in std::mem::take(&mut self.composes) {
            if c.is_blank() && c.draft_id.is_none() {
                keep::remove(&c.key);
            } else if c.dirty_since.is_some() || c.saving {
                todo.push((c, false));
            }
        }
        // big attachments on a slow connection get the time they need
        let bytes: usize = todo.iter().map(|(c, _)| c.files.iter().map(|f| f.2.len()).sum::<usize>()).sum();
        let end = end + std::time::Duration::from_secs(bytes as u64 / 50_000);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut waiting = 0;
        let mut left = 0;
        for (mut c, send) in todo {
            if self.demo && send {
                keep::remove(&c.key);
                continue;
            }
            keep::save(&c);
            let Some(api) = self.idx_of(&c.from.email).and_then(|i| self.accts[i].api.clone()) else {
                left += 1;
                continue;
            };
            let tx = tx.clone();
            waiting += 1;
            std::thread::spawn(move || {
                let res = if send { deliver(&api, &mut c) } else { store(&api, &mut c) };
                if res.is_err() {
                    keep::save(&c);
                }
                let _ = tx.send((c.key.clone(), res.is_ok()));
            });
        }
        for _ in 0..waiting {
            match rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now()).max(std::time::Duration::from_secs(5))) {
                Ok((key, true)) => keep::remove(&key),
                _ => left += 1,
            }
        }
        for a in &self.accts {
            mail::save_cache(a);
        }
        keep::flush();
        if left > 0 && !self.demo {
            let (what, it) = if left == 1 { ("A message wasn't".to_string(), "It's") } else { (format!("{left} messages weren't"), "They're") };
            crate::notify::tell(&format!("{what} sent or saved"), &format!("{it} kept on this PC and will be there when you open gmail-rs again."));
        }
    }
}
