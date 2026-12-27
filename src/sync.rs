//! Keeping up with Gmail: loading lists, conversations and labels, following what happens in the
//! mailbox, and making the user's own changes there. Everything is asked for as rarely as it can
//! be: Gmail only answers so much a minute, and sending needs its share (see api.rs).

use crate::api::{self, Api, History};
use crate::app::{App, now};
use crate::auth;
use crate::mail::{self, Account, Ev, Folder, List};
use crate::model::*;
use crate::outbox::Slot;
use crate::sending::State;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

/// A label change made here. It goes on top of what Gmail says until Gmail knows of it.
#[derive(Clone, Debug)]
pub struct Recent {
    /// the change it belongs to (see [`App::change`])
    pub change: u64,
    /// (app time) forgotten after that; there's no end as long as the change is on its way
    pub until: f64,
    pub acct: String,
    pub threads: Vec<String>,
    /// only these messages (none: every message of the conversations)
    pub msgs: Vec<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl Recent {
    fn about<M: InThread>(&self, m: &M) -> bool {
        self.msgs.is_empty() || self.msgs.iter().any(|x| x == m.id())
    }
}

/// Puts the changes made here a moment ago on top of a conversation's labels.
pub fn redo<M: InThread>(recent: &[Recent], acct: &str, thread: &str, messages: &mut [M]) -> bool {
    let mut any = false;
    for r in recent.iter().filter(|r| r.acct == acct && r.threads.iter().any(|t| t == thread)) {
        for m in messages.iter_mut() {
            if r.about(m) {
                let l = m.labels_mut();
                l.retain(|x| !r.remove.contains(x));
                for a in &r.add {
                    if !l.contains(a) {
                        l.push(a.clone());
                    }
                }
            }
        }
        any = true;
    }
    any
}

/// Changes that can be seen in what Gmail says are done with (and those made before them too).
fn confirm<M: InThread>(recent: &mut Vec<Recent>, acct: &str, thread: &str, messages: &mut [M]) {
    let seen = recent.iter().rposition(|r| {
        r.acct == acct && r.threads.iter().any(|t| t == thread) && messages.iter_mut().all(|m| {
            !r.about(m) || {
                let l = m.labels_mut();
                r.add.iter().all(|a| l.contains(a)) && !r.remove.iter().any(|x| l.contains(x))
            }
        })
    });
    if let Some(k) = seen {
        for r in recent[..=k].iter_mut().filter(|r| r.acct == acct) {
            r.threads.retain(|t| t != thread);
        }
        recent.retain(|r| !r.threads.is_empty());
    }
}

/// Whether a conversation belongs in a folder, by its labels.
pub(crate) fn belongs(folder: &Folder, tabs: bool, t: &ThreadSummary) -> bool {
    let away = |m: &MsgMeta| m.labels.iter().any(|l| l == TRASH || l == SPAM);
    let with = |label: &str| t.messages.iter().any(|m| !away(m) && m.labels.iter().any(|l| l == label));
    match folder {
        Folder::Label(l) if l == TRASH || l == SPAM => t.has(l),
        Folder::Label(l) if l == SNOOZED || l == SCHEDULED => true,
        Folder::Label(l) => with(l),
        Folder::Inbox if tabs => t.messages.iter().any(|m| !away(m) && m.labels.iter().any(|l| l == INBOX) && !m.labels.iter().any(|l| [CAT_PROMOTIONS, CAT_SOCIAL, CAT_UPDATES].contains(&l.as_str()))),
        Folder::Inbox => with(INBOX),
        Folder::Tab(c) => with(INBOX) && with(c),
        Folder::Unified(q) if q.is_empty() => with(INBOX),
        Folder::Search(q) | Folder::Unified(q) if ["in:trash", "in:spam", "in:anywhere"].iter().any(|x| q.contains(x)) => true,
        _ => t.messages.iter().any(|m| !away(m)),
    }
}

/// How often the account on screen is looked at (s). It's 2 units a time.
const LOOK: f64 = 5.0;
/// ... while the window isn't in use
const LOOK_AWAY: f64 = 20.0;

impl App {
    // -------------------------------------------------------------- changes

    /// Makes a change in an account's mailbox, after those made before it. A connection that's
    /// gone for a moment isn't the end of it. Returns its number.
    pub(crate) fn change(&mut self, i: usize, what: &str, f: impl Fn(&Api) -> Result<(), String> + Send + 'static) -> u64 {
        self.changes += 1;
        let change = self.changes;
        let Some(a) = self.accts.get(i) else { return change };
        let Some(api) = a.api.clone().filter(|_| !self.demo) else { return change };
        let (acct, what, turn) = (a.info.email.clone(), what.to_string(), api.turn());
        self.on_way.push((change, now(&self.ctx)));
        self.hub.must(move || {
            turn.wait();
            let start = Instant::now();
            let mut tries = 0u32;
            let res = loop {
                match f(&api) {
                    Err(e) if api::is_network(&e) && start.elapsed() < Duration::from_secs(90) => {
                        tries += 1;
                        std::thread::sleep(Duration::from_millis(500 << tries.min(4)));
                    }
                    r => break r,
                }
            };
            Ev::Done { acct, what, change, res }
        });
        change
    }

    /// Notes a label change, so that answers from just before it don't undo it on screen.
    pub(crate) fn remember(&mut self, change: u64, acct: &str, threads: &[String], msgs: &[String], add: &[String], remove: &[String]) {
        let until = if self.demo { now(&self.ctx) + 15.0 } else { f64::INFINITY };
        self.recent.push(Recent { change, until, acct: acct.into(), threads: threads.to_vec(), msgs: msgs.to_vec(), add: add.to_vec(), remove: remove.to_vec() });
    }

    /// "Undo" can be clicked for ten seconds from when the change is made: Gmail, too, only says
    /// that something's archived when it is. With a slow connection it would be gone before that.
    pub(crate) fn time_undo(&mut self, t: f64) {
        self.on_way.retain(|x| t - x.1 < 100.0);
        let Some(first) = self.on_way.iter().map(|x| x.0).min() else { return };
        for x in self.toasts.iter_mut().filter(|x| x.undo.is_some() && first <= x.after) {
            x.until = x.until.max(t + 10.0);
        }
    }

    /// A change is made, or it couldn't be.
    pub(crate) fn change_done(&mut self, acct: String, what: String, change: u64, res: Result<(), String>) {
        self.on_way.retain(|x| x.0 != change);
        let until = now(&self.ctx) + 15.0;
        let Some(i) = self.idx_of(&acct) else { return };
        let Err(e) = res else {
            self.recent.iter_mut().filter(|r| r.change == change).for_each(|r| r.until = until);
            self.look(i);
            return;
        };
        self.recent.retain(|r| r.change != change);
        self.toast(format!("Couldn't {what}: {}", crate::sending::plain(&e)), None);
        // back to how it is in Gmail
        if what.contains("label") {
            self.load_labels(i);
        }
        self.accts[i].threads.values_mut().for_each(|t| t.history_id = 0);
        self.account_error(i, e);
        self.reload(i);
        self.look(i);
    }

    /// The list on screen again, if this account has a part in it, and the open conversation.
    pub(crate) fn reload(&mut self, i: usize) {
        if self.folder.is_unified() {
            self.load_list_of(i, 0, true);
        } else if i == self.cur {
            let page = self.list().map_or(0, |l| l.page);
            self.load_list(page, true);
        }
        if let Some(id) = self.open.clone().filter(|_| i == self.cur) {
            self.open_thread_quiet(&id);
        }
    }

    /// Something was changed in Gmail just now: its history is looked at right away, and twice
    /// more (it can be a second behind).
    pub(crate) fn look(&mut self, i: usize) {
        let t = now(&self.ctx);
        if let Some(a) = self.accts.get_mut(i) {
            a.looks = vec![t, t + 1.0, t + 3.0];
        }
        self.ctx.request_repaint();
    }

    // -------------------------------------------------------------- looking for news

    /// Every frame: what's due.
    pub(crate) fn keep_up(&mut self, t: f64) {
        if self.demo || self.accts.is_empty() {
            return;
        }
        self.recent.retain(|r| r.until > t);
        // the account on screen every few seconds (all of them with the combined inbox); the
        // others' unread counts every minute
        let every = if self.ctx.input(|i| i.focused) { LOOK } else { LOOK_AWAY };
        for i in 0..self.accts.len() {
            let shown = i == self.cur || self.folder.is_unified();
            let a = &mut self.accts[i];
            let due = a.looks.first().is_some_and(|x| *x <= t);
            if a.api.is_some() && !a.polling && (due || shown && t - a.last_poll > every) {
                a.looks.retain(|x| *x > t);
                self.poll(i);
            }
            if shown && self.accts[i].again_at > 0.0 && self.accts[i].again_at <= t {
                self.load_again(i);
            }
            if let Some(next) = self.accts[i].looks.first() {
                self.ctx.request_repaint_after(Duration::from_secs_f64((next - t).clamp(0.02, 5.0)));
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
        self.ctx.request_repaint_after(Duration::from_secs_f64(every));
    }

    pub(crate) fn poll(&mut self, idx: usize) {
        let t = now(&self.ctx);
        let Some(a) = self.accts.get_mut(idx) else { return };
        let Some(api) = a.api.clone() else { return };
        if a.polling {
            // (what happened meanwhile may have been too late for that answer)
            a.looks.push(t);
            return;
        }
        a.polling = true;
        a.last_poll = t;
        let (acct, start) = (a.info.email.clone(), a.history);
        self.hub.run(move || {
            let here = |r: Result<(String, u64), String>| r.map(|(_, h)| History { start: h, history_id: h, ..Default::default() });
            if start == 0 {
                return Ev::History { acct, res: here(api.profile()), expired: false };
            }
            match api.history(start) {
                Ok(h) => Ev::History { acct, res: Ok(h), expired: false },
                Err(api::HistoryErr::Expired) => Ev::History { acct, res: here(api.profile()), expired: true },
                Err(api::HistoryErr::Other(e)) => Ev::History { acct, res: Err(e), expired: false },
            }
        });
    }

    pub(crate) fn poll_unread(&mut self, idx: usize) {
        let Some(a) = self.accts.get(idx) else { return };
        let Some(api) = a.api.clone() else { return };
        let email = a.info.email.clone();
        self.hub.run(move || Ev::Unread { acct: email, res: api.unread_count(INBOX) });
    }

    /// Something couldn't be loaded. When that passes (no connection, trouble at Gmail's end), it's
    /// asked for again by itself: as soon as Gmail answers anything, or after a while.
    pub(crate) fn fell_behind(&mut self, i: usize, e: &str) {
        let t = now(&self.ctx);
        let a = &mut self.accts[i];
        if api::is_temporary(e) && a.again_at <= t {
            a.fails += 1;
            a.again_at = t + 1.5 * f64::from(1u32 << a.fails.min(6));
        }
    }

    /// What's on screen of this account, once more after it couldn't be loaded.
    fn load_again(&mut self, i: usize) {
        self.accts[i].again_at = 0.0;
        self.load_labels(i);
        self.reload(i);
    }

    /// What happened in a mailbox since the last look.
    pub(crate) fn history_came(&mut self, acct: String, res: Result<History, String>, expired: bool) {
        let Some(i) = self.idx_of(&acct) else { return };
        self.accts[i].polling = false;
        let h = match res {
            Ok(h) => h,
            Err(e) => return self.account_error(i, e),
        };
        let first = self.accts[i].history == 0;
        self.accts[i].history = h.history_id;
        self.back_online(i);
        if expired {
            // too much happened to follow it: everything again
            self.accts[i].threads.values_mut().for_each(|t| t.history_id = 0);
            self.load_labels(i);
            self.reload(i);
            return;
        }
        // rows and conversations here, right away
        let open = self.open.clone().filter(|_| i == self.cur);
        let mut late = false;
        let a = &mut self.accts[i];
        for l in a.lists.values_mut() {
            for t in &mut l.threads {
                let what = h.threads.get(&t.id).map_or(&[][..], |w| w);
                let before = if what.iter().any(|c| c.what == What::Gone) { t.messages.clone() } else { vec![] };
                let res = follow(&mut t.history_id, &mut t.messages, h.start, h.history_id, what);
                // (a draft that was saved again is another message: the row stays as it is until
                // that one is here, or it would be gone for a moment)
                if t.messages.is_empty() && res.is_err_and(|missing| !missing.is_empty()) {
                    t.messages = before;
                }
                if !what.is_empty() {
                    confirm(&mut self.recent, &acct, &t.id, &mut t.messages);
                    redo(&self.recent, &acct, &t.id, &mut t.messages);
                }
            }
            l.threads.retain(|t| !t.messages.is_empty());
        }
        for t in a.threads.values_mut() {
            let what = h.threads.get(&t.id).map_or(&[][..], |w| w);
            t.lacks.retain(|m| !what.iter().any(|c| c.msg == *m && c.what == What::Gone));
            match follow(&mut t.history_id, &mut t.messages, h.start, h.history_id, what) {
                Err(missing) if !missing.is_empty() => {
                    t.history_id = h.history_id;
                    t.lacks.extend(missing);
                    t.lacks.sort();
                    t.lacks.dedup();
                }
                Err(_) if !what.is_empty() => late |= open.as_ref() == Some(&t.id),
                _ => {}
            }
            if !what.is_empty() {
                redo(&self.recent, &acct, &t.id, &mut t.messages);
            }
        }
        a.threads.retain(|_, t| !t.messages.is_empty());
        if h.threads.is_empty() || first {
            return;
        }
        a.arrived.extend(h.added.iter().map(|m| m.0.clone()));
        let n = a.arrived.len();
        a.arrived.drain(..n.saturating_sub(300));
        let muted: Vec<(String, String)> = h
            .threads
            .iter()
            .filter(|(t, _)| self.local.is_muted(&acct, t))
            .flat_map(|(t, what)| what.iter().filter(|c| matches!(&c.what, What::Added(l) if l.iter().any(|x| x == INBOX) && !l.iter().any(|x| x == SENT))).map(|c| (t.clone(), c.msg.clone())))
            .collect();
        self.sort_out(i, muted, false);
        let gone: Vec<&str> = h.threads.values().flatten().filter(|c| c.what == What::Gone).map(|c| c.msg.as_str()).collect();
        self.close_vanished(&acct, &gone);
        // the open conversation got a message (one that isn't being written or sent right here)
        if let Some(id) = open {
            let lacks = self.accts[i].threads.get(&id).map(|t| t.lacks.clone()).unwrap_or_default();
            let new: Vec<String> = lacks.into_iter().filter(|m| !self.is_mine(m)).collect();
            if late {
                self.open_thread_quiet(&id);
            } else if !new.is_empty() {
                self.complete(i, &id, new);
            }
        }
        // the list on screen: what came in, and what isn't in it any more
        if self.folder.is_unified() {
            self.load_list_of(i, 0, true);
        } else if i == self.cur {
            let page = self.list().map_or(0, |l| l.page);
            self.load_list(page, true);
        }
        self.load_counts(i, &h.labels);
    }

    /// New mail in a muted conversation isn't for the inbox, and a blocked sender's (`spam`) goes to
    /// Spam. The helper sees to that as well; done here too, it isn't even on screen for a moment.
    fn sort_out(&mut self, i: usize, msgs: Vec<(String, String)>, spam: bool) {
        if msgs.is_empty() {
            return;
        }
        let acct = self.accts[i].info.email.clone();
        let (add, remove) = (if spam { vec![SPAM.to_string()] } else { vec![] }, vec![INBOX.to_string()]);
        let (threads, ids): (Vec<String>, Vec<String>) = msgs.into_iter().unzip();
        self.accts[i].apply(&threads, &ids, &add, &remove);
        let m = ids.clone();
        let change = self.change(i, "sort out new mail", move |api| api.modify_messages(&m, if spam { &[SPAM] } else { &[] }, &[INBOX]));
        self.remember(change, &acct, &threads, &ids, &add, &remove);
    }

    /// Whether a message is the draft of something being written or sent here (or discarded).
    pub(crate) fn is_mine(&self, msg: &str) -> bool {
        self.composes.iter().any(|c| c.draft.is_message(msg)) || self.sends.iter().any(|s| s.c.draft.is_message(msg)) || self.gone.iter().any(|g| g.is_message(msg))
    }

    // -------------------------------------------------------------- labels

    /// All labels of an account with their counts (a unit each), and its name and picture.
    pub fn load_labels(&mut self, idx: usize) {
        let t = now(&self.ctx);
        let Some(a) = self.accts.get_mut(idx) else { return };
        let email = a.info.email.clone();
        if self.demo {
            let l = crate::demo::labels(idx);
            let all = crate::demo::threads(idx, &Folder::All, false).len() as u32;
            self.hub.send_now(Ev::Labels(email.clone(), Ok((l, all))));
            for (tab, n, names) in crate::demo::tab_counts(idx) {
                self.hub.send_now(Ev::Tab { acct: email.clone(), tab, n, names });
            }
            return;
        }
        let Some(api) = a.api.clone() else { return };
        a.labels_at = t;
        // pick up a new name or profile picture: at start, then every few hours
        if a.profile_checked == 0.0 || t - a.profile_checked > 6.0 * 3600.0 {
            a.profile_checked = t;
            let (api, e) = (api.clone(), email.clone());
            self.hub.run(move || Ev::Profile { acct: e, sent: api.sent_name().ok(), res: api.owner() });
        }
        // whether the vacation responder is on (the line at the top says so)
        if a.away_at == 0.0 || t - a.away_at > 3600.0 {
            a.away_at = t;
            let (api, acct) = (api.clone(), email.clone());
            self.hub.run(move || Ev::Vacation { res: api.vacation(), acct });
        }
        self.hub.run(move || Ev::Labels(email, api.labels()));
        self.load_tabs(idx);
    }

    /// The new mail in the inbox's other tabs, if they're on.
    fn load_tabs(&mut self, idx: usize) {
        let a = &self.accts[idx];
        if !self.s.tabs(&a.info.email) {
            return;
        }
        for tab in [CAT_PROMOTIONS, CAT_SOCIAL, CAT_UPDATES] {
            let Some(api) = a.api.clone() else { return };
            let acct = a.info.email.clone();
            self.hub.run(move || {
                let (n, names) = match api.threads(&[INBOX, tab, UNREAD], "", None, 3) {
                    Ok((t, next, _)) => {
                        let n = if next.is_some() { api.count_threads(&[INBOX, tab, UNREAD]).unwrap_or(t.len() as u32) } else { t.len() as u32 };
                        (n, t.iter().filter_map(|t| t.messages.last().map(crate::app::short_sender)).collect())
                    }
                    Err(_) => return Ev::Nothing,
                };
                Ev::Tab { acct, tab: tab.to_string(), n, names }
            });
        }
    }

    /// The counts of the labels something happened to.
    fn load_counts(&mut self, idx: usize, touched: &BTreeSet<String>) {
        let t = now(&self.ctx);
        let a = &self.accts[idx];
        // (a label made somewhere else; and changes to labels as such aren't in the history)
        if touched.iter().any(|l| l.starts_with("Label_") && a.label(l).is_none()) && t - a.labels_at > 5.0 || t - a.labels_at > 600.0 {
            self.load_labels(idx);
            return;
        }
        let ids: Vec<String> = touched.iter().filter(|l| a.label(l).is_some()).cloned().collect();
        let (Some(api), acct) = (a.api.clone(), a.info.email.clone()) else { return };
        self.hub.run(move || match api.counts(&ids) {
            Ok((l, all_mail)) => Ev::Counts { acct, labels: l.into_iter().flatten().collect(), all_mail },
            Err(_) => Ev::Nothing,
        });
        if touched.iter().any(|l| l == UNREAD || l == INBOX || l.starts_with("CATEGORY_")) {
            self.load_tabs(idx);
        }
    }

    /// How many conversations there are in a folder, where Gmail says so.
    fn total_of(&self, i: usize, folder: &Folder) -> Option<u32> {
        let a = &self.accts[i];
        let label = |id: &str| a.label(id).map(|l| l.threads_total);
        let n = match folder {
            Folder::All => Some(a.all_mail),
            Folder::Inbox if !self.s.tabs(&a.info.email) => label(INBOX),
            Folder::Label(id) if id == DRAFT => label(id).map(|n| self.drafts_left(i, n)),
            Folder::Label(id) => label(id),
            _ => None,
        };
        n.filter(|n| *n > 0)
    }

    /// Gmail counted the drafts: which of them are messages that are open or on their way here.
    pub(crate) fn note_drafts(&mut self, i: usize) {
        if self.demo {
            return;
        }
        let a = &self.accts[i];
        let mut own: Vec<Slot> = self.composes.iter().chain(self.sends.iter().filter(|s| !matches!(s.at, State::Sent(..))).map(|s| &s.c)).filter(|c| c.from.email == a.info.email).map(|c| c.draft.clone()).collect();
        // (discarded, but Gmail may still have it)
        own.extend(a.counted.iter().filter(|d| self.gone.iter().any(|g| g.same(d))).cloned());
        own.retain(Slot::exists);
        self.accts[i].counted = own;
    }

    /// How many drafts there are to go on with, of all that Gmail has: a message that was sent,
    /// is to go out later or was discarded isn't one for whoever looks, though it's there as one
    /// until it's gone.
    pub(crate) fn drafts_left(&self, i: usize, all: u32) -> u32 {
        let a = &self.accts[i];
        let timed = self.local.scheduled.iter().filter(|s| s.acct == a.info.email).count();
        let away = a.counted.iter().filter(|d| self.sends.iter().any(|s| s.c.draft.same(d)) || self.gone.iter().any(|g| g.same(d))).count();
        all.saturating_sub((timed + away) as u32)
    }

    /// The lists' totals, after Gmail counted again. (Its own estimate for a list is rough, often
    /// exactly 201: where there's no real total, a list with more pages shows "of many".)
    pub(crate) fn note_totals(&mut self, i: usize) {
        let size = self.s.page_size;
        let known: Vec<(Folder, Option<u32>)> = self.accts[i].lists.keys().map(|f| (f.clone(), self.total_of(i, f))).collect();
        for (f, total) in known {
            let Some(l) = self.accts[i].lists.get_mut(&f).filter(|l| l.loaded) else { continue };
            let shown = l.threads.len() as u32 + l.page as u32 * size;
            l.est = match total {
                Some(t) => t.max(shown),
                None if l.next.is_some() || l.loading => 0,
                None => shown,
            };
        }
    }

    pub(crate) fn counts_came(&mut self, acct: &str, labels: Vec<Label>, all_mail: u32) {
        let Some(i) = self.idx_of(acct) else { return };
        let a = &mut self.accts[i];
        a.all_mail = all_mail;
        for l in labels {
            if let Some(x) = a.labels.iter_mut().find(|x| x.id == l.id) {
                *x = l;
            }
        }
        a.unread = a.label_unread(INBOX);
        self.note_drafts(i);
        self.note_totals(i);
    }

    // -------------------------------------------------------------- lists

    /// Loads (or reloads) a page of the current folder. `quiet`: what's there stays on screen
    /// until all of it is there.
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
    pub(crate) fn load_list_of(&mut self, cur: usize, page: usize, quiet: bool) {
        let folder = self.folder.clone();
        let size = self.s.page_size.clamp(10, 100);
        let (demo, t) = (self.demo, now(&self.ctx));
        let Some(a) = self.accts.get_mut(cur) else { return };
        let tabs = self.s.tabs(&a.info.email) && !folder.is_unified();
        let email = a.info.email.clone();
        let api = a.api.clone();
        let list = a.lists.entry(folder.clone()).or_default();
        // being loaded already: then once more after that, as something may have changed since
        if list.loading && list.asked.0 == page && t - list.asked.1 < 120.0 && !demo {
            list.again = true;
            return;
        }
        list.seq += 1;
        let seq = list.seq;
        (list.loading, list.again, list.asked) = (true, false, (page, t));
        list.quiet = quiet && list.loaded && list.page == page;
        if !quiet {
            list.error = None;
        }
        if list.tokens.is_empty() {
            list.tokens.push(None);
        }
        let token = list.tokens.get(page).cloned().flatten();
        let steps = !list.quiet && !folder.is_unified();
        // what's snoozed or scheduled on this PC is listed first in those folders
        let (extra, made) = self.local_rows(&email, &folder);
        if demo {
            let mut t = crate::demo::threads(cur, &folder, tabs);
            if page == 0 && (!extra.is_empty() || !made.is_empty()) {
                let all = crate::demo::threads(cur, &Folder::All, false);
                let mut first: Vec<ThreadSummary> = extra.iter().filter_map(|id| all.iter().find(|x| x.id == *id).cloned()).collect();
                first.extend(made.into_iter().filter(|m| !extra.contains(&m.id)));
                t.retain(|x| !first.iter().any(|f| f.id == x.id));
                first.append(&mut t);
                t = first;
            }
            let n = t.len() as u32;
            for m in t.iter().filter_map(|t| crate::demo::thread(cur, &t.id)).flat_map(|t| t.messages) {
                if let Some(a) = self.accts.get_mut(cur) {
                    a.clips.learn(&m.id, crate::clips::files_of(&m));
                }
            }
            self.hub.send_now(Ev::List { acct: email, folder, page, seq, more: false, res: Ok((t, None, n)) });
            return;
        }
        let Some(api) = api else {
            if let Some(a) = self.accts.get_mut(cur) {
                a.error = Some(auth::REAUTH.into());
                if let Some(list) = a.lists.get_mut(&folder) {
                    list.loading = false;
                    list.error = Some(auth::REAUTH.into());
                }
            }
            return;
        };
        let (view, tell) = (self.view.clone(), self.hub.teller());
        let shown = view.load(SeqCst);
        self.hub.run(move || {
            let (labels, q) = folder.query(tabs);
            let l: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
            let local = page == 0 && (!extra.is_empty() || !made.is_empty());
            let part = |rows: Vec<ThreadSummary>, next: Option<String>| {
                let wanted = view.load(SeqCst) == shown;
                if wanted && steps && !local && !rows.is_empty() {
                    tell(Ev::List { acct: email.clone(), folder: folder.clone(), page, seq, more: true, res: Ok((rows, next, 0)) });
                }
                wanted
            };
            let res = api.threads_in_steps(&l, &q, token.as_deref(), size, &part).map(|(mut v, next, est)| {
                if local {
                    let missing: Vec<String> = extra.iter().filter(|id| !v.iter().any(|t| t.id == **id)).cloned().collect();
                    let got = if missing.is_empty() { vec![] } else { api.summaries(&missing).unwrap_or_default() };
                    let mut first: Vec<ThreadSummary> = extra.iter().filter_map(|id| got.iter().chain(v.iter()).find(|t| t.id == *id).cloned()).collect();
                    // scheduled mail Gmail can't list (yet): a row made from what's known
                    let have: Vec<String> = first.iter().map(|f| f.id.clone()).collect();
                    first.extend(made.into_iter().filter(|m| !have.contains(&m.id)));
                    v.retain(|t| !first.iter().any(|f| f.id == t.id));
                    first.append(&mut v);
                    v = first;
                }
                (v, next, est)
            });
            Ev::List { acct: email, folder, page, seq, more: false, res }
        });
    }

    /// The rows of a list. `more`: that's only the first of them, the others follow.
    pub(crate) fn list_came(&mut self, acct: String, folder: Folder, page: usize, seq: u64, more: bool, res: Result<(Vec<ThreadSummary>, Option<String>, u32), String>) {
        let Some(i) = self.idx_of(&acct) else { return };
        let is_current = i == self.cur && folder == self.folder;
        let tabs_on = self.s.tabs(&acct);
        if let Ok((rows, ..)) = &res {
            let arrived = &mut self.accts[i].arrived;
            let new: Vec<(&String, &MsgMeta)> = rows.iter().flat_map(|t| t.messages.iter().map(move |m| (&t.id, m))).filter(|m| arrived.contains(&m.1.id)).collect();
            arrived.retain(|x| !new.iter().any(|m| m.1.id == *x));
            let from_blocked = |m: &MsgMeta| self.local.is_blocked(&acct, &m.from_email) && !m.labels.iter().any(|l| l == SPAM || l == SENT);
            let spam = new.into_iter().filter(|m| from_blocked(m.1)).map(|(t, m)| (t.clone(), m.id.clone())).collect();
            self.sort_out(i, spam, true);
        }
        let a = &mut self.accts[i];
        let api = a.api.clone();
        let Some(list) = a.lists.get_mut(&folder) else { return };
        if list.seq != seq {
            return;
        }
        let again = !more && std::mem::take(&mut list.again) && folder == self.folder;
        list.loading = more;
        let (mut threads, next, _) = match res {
            Ok(x) => x,
            Err(e) => {
                // (nobody waited for the rest of it)
                if e != api::NOT_WANTED {
                    list.error = Some(e.clone());
                    if folder == self.folder {
                        self.fell_behind(i, &e);
                    }
                    self.account_error(i, e);
                }
                if again {
                    self.load_list_of(i, page, true);
                }
                return;
            }
        };
        // Rows changed here stay where they are until the list is opened anew, like in Gmail: a
        // conversation isn't unread any more once it's opened, but it doesn't vanish from a
        // search for unread mail that very moment. And what was brought back a moment ago
        // ("Undo") isn't taken away by an answer that doesn't know of it.
        if list.quiet && !more {
            // (what's older than all of a full page is on the next one)
            let oldest = threads.iter().map(|t| t.date()).min().filter(|_| next.is_some());
            for (k, old) in list.threads.iter().enumerate() {
                let recent = self.recent.iter().any(|r| r.acct == acct && r.threads.contains(&old.id));
                if !(self.kept.contains(&old.id) || recent) || threads.iter().any(|t| t.id == old.id) || oldest.is_some_and(|o| old.date() < o) {
                    continue;
                }
                let mut row = api.as_ref().and_then(|a| a.row(&old.id)).unwrap_or_else(|| old.clone());
                redo(&self.recent, &acct, &row.id, &mut row.messages);
                let away = row.messages.iter().all(|m| m.labels.iter().any(|l| l == TRASH || l == SPAM));
                if self.kept.contains(&old.id) && (!away || folder.is_trash_or_spam()) || belongs(&folder, tabs_on, &row) {
                    // (after the one it came after, wherever that is now)
                    let place = |t: &ThreadSummary| threads.iter().position(|x| x.id == t.id);
                    let at = list.threads[..k].iter().rev().find_map(place).map(|p| p + 1).or_else(|| list.threads[k + 1..].iter().find_map(place)).unwrap_or(threads.len());
                    threads.insert(at, row);
                }
            }
        }
        crate::sending::patch(&self.sends, &self.gone, &acct, &folder, page == 0, &mut threads);
        // archived or moved a moment ago: an older answer doesn't bring it back
        let (recent, kept) = (&self.recent, &self.kept);
        threads.retain_mut(|t| !redo(recent, &acct, &t.id, &mut t.messages) || kept.contains(&t.id) || belongs(&folder, tabs_on, t));
        // what's to be sent later is in Scheduled, not in Drafts
        if folder == Folder::Label(DRAFT.into()) {
            threads.retain(|t| {
                let timed = self.local.scheduled.iter().filter(|s| s.acct == acct && (s.thread == t.id || s.draft == t.id)).count();
                timed == 0 || t.messages.iter().filter(|m| m.labels.iter().any(|l| l == DRAFT) && !m.labels.iter().any(|l| l == TRASH)).count() > timed
            });
        }
        // the combined inbox keeps every page it has loaded, in one long list
        if folder.is_unified() {
            let fresh: HashSet<String> = threads.iter().map(|t| t.id.clone()).collect();
            let oldest = threads.iter().map(|t| t.date()).min().unwrap_or(i64::MAX);
            let further = next.is_some();
            let mut old = std::mem::take(&mut list.threads);
            // (between those from the last time the app ran and these there can be a gap)
            if std::mem::take(&mut list.past) {
                old.clear();
            }
            old.retain(|t| !fresh.contains(&t.id) && (page > 0 || further && t.date() < oldest));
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
        list.next = next.clone();
        list.tokens.truncate(page + 1);
        if next.is_some() {
            list.tokens.push(next);
        }
        a.error = None;
        a.fails = 0;
        a.learn_from_list(&threads);
        if let Some(l) = a.lists.get_mut(&folder) {
            l.threads = threads;
        }
        self.note_totals(i);
        if folder == mail::HOME && page == 0 && !more {
            mail::save_cache(&self.accts[i], self.s.rows());
        }
        if is_current && !folder.is_unified() && !self.all_matching {
            self.selected.retain(|id| self.accts[i].lists[&folder].threads.iter().any(|t| t.id == *id));
        }
        if again {
            self.load_list_of(i, page, true);
        }
    }

    // -------------------------------------------------------------- conversations

    /// A conversation as it's kept here, if nothing can have happened to it since.
    fn fresh(&self, i: usize, id: &str) -> Option<&Thread> {
        let a = self.accts.get(i)?;
        let t = a.threads.get(id)?;
        (a.history > 0 && t.history_id >= a.history && t.lacks.is_empty() && now(&self.ctx) - a.last_poll < 3.0 * LOOK_AWAY).then_some(t)
    }

    /// Asks for a conversation again, whatever is known of it.
    pub(crate) fn open_thread_quiet(&mut self, id: &str) {
        let Some(a) = self.acct() else { return };
        let (acct, id) = (a.info.email.clone(), id.to_string());
        if let Some(api) = a.api.clone() {
            self.hub.run(move || Ev::Thread { res: api.thread(&id), acct, id });
        }
    }

    /// Gets the conversation that was opened: from here if it's all there, or from Gmail.
    pub(crate) fn fetch_thread(&mut self, i: usize, id: &str) {
        let Some(a) = self.accts.get(i) else { return };
        let acct = a.info.email.clone();
        if let Some(t) = self.fresh(i, id).cloned() {
            self.hub.send_now(Ev::Thread { acct, id: id.to_string(), res: Ok(t) });
            return;
        }
        self.open_thread_quiet(id);
    }

    /// Gets messages a conversation lacks, and nothing else of it.
    fn complete(&mut self, i: usize, id: &str, missing: Vec<String>) {
        let Some((t, api)) = self.accts.get(i).and_then(|a| Some((a.threads.get(id)?.clone(), a.api.clone()?))) else { return };
        let (acct, id) = (self.accts[i].info.email.clone(), id.to_string());
        self.hub.run(move || Ev::Thread { res: api.complete(t, &missing), acct, id });
    }

    /// Puts the labels a conversation has by now on an answer that was asked for before that.
    pub(crate) fn catch_up(&self, i: usize, t: &mut Thread) {
        let a = &self.accts[i];
        if let Some(c) = a.threads.get(&t.id).filter(|c| c.history_id > t.history_id) {
            for m in &mut t.messages {
                if let Some(x) = c.messages.iter().find(|x| x.id == m.id) {
                    m.labels = x.labels.clone();
                }
            }
        }
        redo(&self.recent, &a.info.email, &t.id, &mut t.messages);
    }

    /// Looks up who an account has written to, for the suggestions in the To box. Once, in the
    /// background: it takes a while.
    pub(crate) fn learn_contacts(&mut self, email: &str) {
        let demo = self.demo;
        let Some(a) = self.accts.iter_mut().find(|a| a.info.email == email) else { return };
        if a.contacts_asked || demo {
            return;
        }
        let Some(api) = a.api.clone() else { return };
        a.contacts_asked = true;
        let acct = email.to_string();
        self.hub.run(move || Ev::Contacts { acct, res: api.later().written_to(100) });
    }

    pub(crate) fn contacts_came(&mut self, acct: &str, res: Result<(Vec<Address>, HashMap<String, (u32, i64)>), String>) {
        let Some(i) = self.idx_of(acct) else { return };
        let a = &mut self.accts[i];
        let Ok((who, often)) = res else {
            a.contacts_asked = false; // offline perhaps: another time
            return;
        };
        a.learn(who.iter());
        for (email, (n, last)) in often {
            let w = a.written.entry(email).or_default();
            *w = (w.0.max(n), w.1.max(last));
        }
        mail::save_cache(a, self.s.rows());
    }
}

impl List {
    /// Its first rows are being waited for.
    pub fn is_new(&self) -> bool {
        self.loading && !self.loaded
    }
}

impl Account {
    /// The conversation's row, from the list that knows the most of it: one that was loaded a
    /// while ago may lack a message that came since.
    pub fn row(&self, id: &str) -> Option<&ThreadSummary> {
        self.lists.values().flat_map(|l| l.threads.iter()).filter(|t| t.id == id).max_by_key(|t| (t.history_id, t.messages.len()))
    }
}
