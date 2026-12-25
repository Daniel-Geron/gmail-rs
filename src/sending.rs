//! A message after "Send", as the window shows it: the toast with "Undo", its place in the
//! conversation and the lists until Gmail has it there, and the outbox. Also everything a
//! message goes through before that: opening it, saving it as a draft, closing and discarding.
//! (How it gets to Gmail is in outbox.rs, how it's written in write.rs.)

use crate::api::{Api, is_network, is_temporary};
use crate::app::{Act, App, Popup, Toast, UndoKind, now};
use crate::compose::{Compose, Kind, mentions_attachment};
use crate::mail::{Ev, Folder};
use crate::mime::Part;
use crate::model::*;
use crate::outbox::{self, Ctl, Out, Slot, Step, now_ms, signed_out};
use crate::people;
use crate::theme::{bold, font};
use crate::widgets::pill;
use egui::{Align, Layout, RichText, vec2};
use std::collections::HashMap;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Every account's way to Gmail, for threads that go on when somebody signs in again.
pub type Apis = Arc<Mutex<HashMap<String, Api>>>;

/// How far a message is.
pub enum State {
    /// on its way to Gmail (0 to 1)
    Uploading(f32),
    /// Gmail has it, and sends it at this time (unix ms)
    Ready(i64),
    /// why it couldn't go yet, and when it's tried again
    Waiting(String, i64),
    /// its id in Gmail, and when it was sent (app time)
    Sent(String, f64),
}

/// A message that's being sent.
pub struct Sending {
    /// as it was when "Send" was clicked
    pub c: Compose,
    ctl: Arc<Ctl>,
    toast: Option<u64>,
    pub at: State,
    /// its conversation, once it's known
    pub thread: Option<String>,
    /// how it's shown there until Gmail's own copy is loaded
    pub msg: Message,
    /// "Send & archive": how to take the archiving back
    archived: Vec<UndoKind>,
    /// it had to wait, and that was said: when it's out, that's said too
    late: bool,
    /// what it had to wait for when that was said last (see [`kind`])
    said: Option<(bool, bool)>,
}

impl Sending {
    pub fn waits(&self) -> bool {
        matches!(self.at, State::Waiting(..))
    }
}

/// What a message waits for: a connection, signing in, or Gmail itself.
fn kind(e: &str) -> (bool, bool) {
    (is_network(e), signed_out(e))
}

const BROKE: &str = "Something went wrong in gmail-rs itself.";

/// Gmail's error in words.
pub fn plain(e: &str) -> String {
    let low = e.to_lowercase();
    let has = |t: &str| low.contains(t);
    if signed_out(e) {
        "This account is signed out.".into()
    } else if e == BROKE {
        e.into()
    } else if is_network(e) {
        "There's no connection to Gmail.".into()
    } else if e == crate::auth::NO_MAIL || e == crate::auth::MORE_ACCESS {
        e.into()
    } else if crate::api::is_gone(e) {
        "It isn't in Gmail any more.".into()
    } else if e.starts_with('5') {
        "Gmail has trouble at the moment. Please try again in a while.".into()
    } else if has("recipient address required") {
        "Please specify at least one recipient.".into()
    } else if let Some(b) = ["to", "cc", "bcc"].iter().find(|b| has(&format!("invalid {b} header"))) {
        let name = ["To", "Cc", "Bcc"].iter().find(|n| n.eq_ignore_ascii_case(b)).unwrap_or(&"To");
        format!("Gmail doesn't accept an address in the \"{name}\" field. Please check the addresses, then send it again.")
    } else if has("label name exists") {
        "There's already a label with that name.".into()
    } else if has("invalid label name") {
        "Gmail doesn't allow that name.".into()
    } else if has("too large") || low.starts_with("413") {
        "The message is too big. Gmail takes 25 MB at most, all attachments together.".into()
    } else if has("sending limit") || has("mail sending") {
        "Gmail has a limit on how much an account can send, and this one has reached it. Please try again later.".into()
    } else if has("rate limit") || has("ratelimit") || has("quota") || low.starts_with("429") {
        "That was too much at once for Gmail. Please try again in a minute.".into()
    } else {
        format!("Gmail's answer was: {e}")
    }
}

/// Puts the messages that are on their way into a list, as if Gmail had them there already, and
/// takes out drafts that aren't any more. (Doing it twice changes nothing.)
pub fn patch(sends: &[Sending], gone: &[Slot], acct: &str, folder: &Folder, first_page: bool, rows: &mut Vec<ThreadSummary>) {
    let is = |id: &str| matches!(folder, Folder::Label(l) if l == id);
    let newest_first = first_page && (*folder == Folder::All || is(SENT));
    let before: Vec<usize> = rows.iter().map(|r| r.messages.len()).collect();
    for r in rows.iter_mut().filter(|_| !gone.is_empty()) {
        r.messages.retain(|m| !gone.iter().any(|g| g.is_message(&m.id)));
    }
    let mut touched = rows.iter().zip(before).any(|(r, n)| r.messages.len() != n);
    for s in sends.iter().filter(|s| s.c.from.email == acct && s.c.quick().is_none()) {
        let Some(thread) = &s.thread else { continue };
        let meta = || MsgMeta {
            id: s.msg.id.clone(),
            from_name: s.c.from.name.clone(),
            from_email: s.c.from.email.clone(),
            to: header(&s.msg.to),
            date: s.msg.date,
            labels: vec![SENT.into()],
            file: s.c.files.iter().any(|f| f.is_file()),
            snippet: s.msg.snippet.clone(),
        };
        if let Some(i) = rows.iter().position(|r| r.id == *thread) {
            let r = &mut rows[i];
            let n = r.messages.len();
            r.messages.retain(|m| !s.c.draft.is_message(&m.id));
            touched |= r.messages.len() != n;
            // Gmail lists the real one by now
            if matches!(&s.at, State::Sent(id, _) if r.messages.iter().any(|m| m.id == *id)) {
                r.messages.retain(|m| m.id != s.msg.id);
                continue;
            }
            if r.messages.iter().any(|m| m.id == s.msg.id) {
                continue;
            }
            r.messages.push(meta());
            r.snippet = s.msg.snippet.clone();
            r.attachment |= s.c.files.iter().any(|f| f.is_file());
            if newest_first {
                let r = rows.remove(i);
                rows.insert(0, r);
            }
        } else if newest_first {
            let attachment = s.c.files.iter().any(|f| f.is_file());
            rows.insert(0, ThreadSummary { id: thread.clone(), history_id: 0, snippet: s.msg.snippet.clone(), subject: s.c.subject.clone(), messages: vec![meta()], attachment });
        }
    }
    if touched {
        rows.retain(|r| !r.messages.is_empty() && (!is(DRAFT) || r.has(DRAFT)));
    }
}

/// People as in a mail's header (so that names with a comma can be read back).
pub(crate) fn header(people: &[Address]) -> String {
    let one = |a: &Address| match a.name.as_str() {
        "" => a.email.clone(),
        n => format!("\"{}\" <{}>", n.replace('"', ""), a.email),
    };
    people.iter().map(one).collect::<Vec<_>>().join(", ")
}

impl App {
    pub(crate) fn api_of(&self, email: &str) -> Option<Api> {
        self.idx_of(email).and_then(|i| self.accts[i].api.clone())
    }

    /// Accounts were added, removed or signed in to again.
    pub fn share_apis(&self) {
        let now: HashMap<String, Api> = self.accts.iter().filter_map(|a| Some((a.info.email.clone(), a.api.clone()?))).collect();
        *self.apis.lock().unwrap_or_else(|e| e.into_inner()) = now;
    }

    // -------------------------------------------------------------- opening messages

    /// A new, empty message from the account on screen.
    pub fn new_message(&mut self) {
        let Some(info) = self.acct().map(|a| a.info.clone()) else { return };
        let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
        let c = Compose::new(self.next_id, &info, &sig);
        self.open_window(c);
    }

    /// Opens a message in a window of its own.
    pub fn open_window(&mut self, mut c: Compose) {
        self.next_id += 1;
        (c.inline, c.minimized, c.maximized) = (false, false, self.s.compose_full);
        c.ui.used = now(&self.ctx);
        let (id, email) = (c.id, c.from.email.clone());
        self.composes.push(c);
        self.fetch_missing(id);
        self.learn_contacts(&email);
    }

    /// Answers or forwards a message of the open conversation, right under it.
    pub fn reply(&mut self, msg: &str, kind: Kind) {
        let t = now(&self.ctx);
        let Some(a) = self.acct() else { return };
        let info = a.info.clone();
        let there = self.open.as_ref().and_then(|o| a.threads.get(o)).and_then(|t| t.messages.iter().find(|m| m.id == msg));
        // (one that's still on its way can be answered, too: see `settle`)
        let sent = || self.sends.iter().find(|s| s.msg.id == msg).map(|s| Message { thread_id: s.thread.clone().unwrap_or_default(), ..s.msg.clone() });
        let Some(m) = there.cloned().or_else(sent) else { return };
        // it's being answered already: go on with that
        if let Some(c) = self.composes.iter_mut().find(|c| !c.closing && c.answers == m.id && c.from.email == info.email && c.quick().is_none()) {
            let id = c.id;
            if c.kind != kind {
                c.set_kind(&m, kind);
                if !c.untouched() {
                    c.touch(t);
                }
            } else {
                c.focus = if c.to.is_empty() { 1 } else { 3 };
            }
            c.minimized = false;
            c.ui.used = t;
            c.ui.reveal = 4;
            self.fetch_missing(id);
            return;
        }
        let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
        let mut c = Compose::reply(self.next_id, &info, &m, kind, &sig);
        self.next_id += 1;
        c.ui.reveal = 4;
        c.ui.used = t;
        let id = c.id;
        self.composes.push(c);
        self.fetch_missing(id);
        self.learn_contacts(&info.email);
    }

    /// Opens a draft to go on writing it, or the window it's open in.
    pub fn edit_draft(&mut self, i: usize, m: &Message) {
        let t = now(&self.ctx);
        if let Some(c) = self.composes.iter_mut().find(|c| c.draft.is_message(&m.id)) {
            (c.minimized, c.closing, c.inline, c.ui.used, c.focus) = (false, false, false, t, 3);
            return;
        }
        let Some(info) = self.accts.get(i).map(|a| a.info.clone()) else { return };
        let mut c = Compose::from_draft(self.next_id, &info, m);
        c.sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
        self.open_window(c);
    }

    /// These messages aren't in Gmail any more. Answers that were open here with one of them as
    /// their draft were discarded or sent somewhere else: they close here too, unless they're
    /// being written on.
    pub fn close_vanished(&mut self, acct: &str, gone: &[&str]) {
        if gone.is_empty() {
            return;
        }
        let ctx = self.ctx.clone();
        let focused = |c: &Compose| c.ui.boxes.iter().chain([&c.ui.body_id, &c.ui.subject_id]).flatten().any(|b| ctx.memory(|m| m.has_focus(*b)));
        self.composes.retain(|c| {
            let vanished = c.inline && c.from.email == acct && c.draft.get().is_some_and(|d| gone.contains(&d.msg.as_str()));
            !vanished || c.dirty_since.is_some() || c.saving || c.closing || c.out.is_some() || focused(c)
        });
    }

    /// A conversation was opened: its unsent answers are opened in it, where they belong.
    pub fn open_drafts(&mut self, i: usize, t: &Thread) {
        let Some(info) = self.accts.get(i).map(|a| a.info.clone()) else { return };
        for m in t.messages.iter().filter(|m| m.has(DRAFT) && !m.has(TRASH)) {
            let known = self.composes.iter().any(|c| c.draft.is_message(&m.id)) || self.sends.iter().any(|s| s.c.draft.is_message(&m.id)) || self.gone.iter().any(|g| g.is_message(&m.id));
            if known || self.local.scheduled_in(&info.email, &t.id).is_some() {
                continue;
            }
            let mut c = Compose::from_draft(self.next_id, &info, m);
            c.sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
            let real: Vec<&Message> = t.messages.iter().filter(|x| !x.has(DRAFT) && x.reaction.is_none()).collect();
            c.answers = real.iter().find(|x| !x.message_id.is_empty() && x.message_id == c.in_reply_to).or(real.last()).map(|x| x.id.clone()).unwrap_or_default();
            // written on somewhere else since it was opened here: that one is newer
            self.composes.retain(|o| !(o.inline && o.answers == c.answers && o.dirty_since.is_none() && !o.saving && !o.ui.boxes.iter().chain([&o.ui.body_id]).flatten().any(|b| self.ctx.memory(|m| m.has_focus(*b)))));
            self.next_id += 1;
            (c.inline, c.focus) = (true, 0);
            let id = c.id;
            self.composes.push(c);
            self.fetch_missing(id);
        }
    }

    /// Opens a message again that was taken back, refused or discarded: in its conversation if
    /// that's on screen, else in a window.
    pub(crate) fn reopen(&mut self, mut c: Compose) -> u64 {
        let t = now(&self.ctx);
        let here = c.thread.is_some() && c.thread == self.open && c.from.email == self.me();
        c.inline = c.inline && here;
        (c.minimized, c.closing, c.saving, c.out, c.archive_after) = (false, false, false, None, false);
        c.saved_note.clear();
        // (its boxes are new ones)
        c.ui = crate::compose::Ui { sel: c.ui.sel, history: std::mem::take(&mut c.ui.history), used: t, reveal: if c.inline { 4 } else { 0 }, ..Default::default() };
        c.focus = if c.to.is_empty() { 1 } else { 3 };
        if !c.draft.holds(c.print()) {
            c.touch(t);
        }
        let id = c.id;
        self.composes.retain(|x| x.id != id);
        self.composes.push(c);
        self.fetch_missing(id);
        id
    }

    // -------------------------------------------------------------- "Send"

    /// Whether there's somebody to send it to and the addresses are ones; else it says what's
    /// wrong, as Gmail does.
    pub fn recipients_ok(&mut self, id: u64) -> bool {
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return false };
        people::finish_all(&self.accts, c);
        let wrong = [(1u8, "To", &c.to), (4, "Cc", &c.cc), (5, "Bcc", &c.bcc)].into_iter().find_map(|(focus, name, p)| p.list.iter().find(|a| !a.valid()).map(|a| (focus, name, if a.email.is_empty() { a.name.clone() } else { a.email.clone() })));
        let (focus, text) = if let Some((focus, name, bad)) = wrong {
            (focus, format!("The address \"{bad}\" in the \"{name}\" field was not recognized. Please make sure that all addresses are properly formed."))
        } else if c.everyone().is_empty() {
            (1, "Please specify at least one recipient.".to_string())
        } else {
            return true;
        };
        self.back_to = Some((id, focus));
        self.popup = Some(Popup::Error { title: "Error".into(), text });
        false
    }

    /// "Send", after asking about anything that looks forgotten.
    pub fn try_send(&mut self, id: u64, archive: bool) {
        if !self.recipients_ok(id) {
            return;
        }
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        c.archive_after = archive;
        if c.ui.loading > 0 {
            // files are still being read: it goes when they're there
            c.ui.send_after = true;
            return;
        }
        let own = c.written();
        let ask = if let Some(word) = mentions_attachment(&own).filter(|_| !c.files.iter().any(|f| f.is_file())) {
            Some(format!("It seems like you forgot to attach a file.\n\nYou wrote \"{word}\" in your message, but there are no files attached. Send anyway?"))
        } else if c.subject.trim().is_empty() && own.trim().is_empty() && !c.files.iter().any(|f| f.is_file()) {
            Some("Send this message without a subject or text in the body?".to_string())
        } else {
            None
        };
        match ask {
            Some(text) => {
                self.back_to = Some((id, 3));
                self.popup = Some(Popup::Confirm { title: "", text, ok: "OK".into(), act: Act::SendNow(id) });
            }
            None => self.send_now(id),
        }
    }

    /// Sends a message that's being written.
    pub fn send_now(&mut self, id: u64) {
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        let c = self.composes.remove(p);
        self.send(c);
    }

    /// Off it goes. From here on it doesn't need this window any more.
    pub fn send(&mut self, mut c: Compose) {
        people::finish_all(&self.accts, &mut c);
        c.out = Some(Out::now(self.s.undo_send.min(30)));
        c.closing = false;
        if let Some(i) = self.idx_of(&c.from.email) {
            self.accts[i].wrote(c.everyone().iter(), now_ms());
        }
        // "Send & archive": the conversation leaves the inbox, and the view goes back
        let mut archived = vec![];
        if let Some(t) = c.thread.clone().filter(|_| c.archive_after) {
            let was_open = self.open.as_deref() == Some(t.as_str());
            if self.any_has(std::slice::from_ref(&t), INBOX) {
                let leaves = self.folder.home_label() == Some(INBOX);
                if !leaves {
                    self.after_leaving(std::slice::from_ref(&t));
                }
                archived = self.modify(vec![t.clone()], vec![], vec![INBOX.into()], None, leaves, false);
            }
            if was_open && self.open.as_deref() == Some(t.as_str()) {
                self.open = None;
            }
        }
        // (the last one's toast makes room, unless there's something to see in it)
        let done: Vec<u64> = self.sends.iter().filter(|s| matches!(s.at, State::Ready(_) | State::Sent(..))).filter_map(|s| s.toast).collect();
        self.toasts.retain(|t| !done.contains(&t.id));
        let key = c.key.clone();
        self.take_along(c, true);
        self.say(&key, "Sending…".into(), f64::INFINITY, true, None);
        if let Some(s) = self.sends.iter_mut().find(|s| s.c.key == key) {
            s.archived = archived;
        }
    }

    /// Starts the thread that takes a message all the way (see outbox.rs).
    fn take_along(&mut self, c: Compose, fresh: bool) {
        let ctl = Arc::new(Ctl::new(&c));
        let msg = Message { date: c.out.as_ref().map_or_else(now_ms, |o| o.since), ..c.as_message(&format!("out:{}", c.key)) };
        // open in the conversation, like every newest message
        self.expanded.insert(msg.id.clone());
        let thread = c.thread.clone();
        let waiting = c.out.as_ref().filter(|o| !o.error.is_empty()).map(|o| (o.error.clone(), o.retry_at));
        let at = waiting.map_or(State::Uploading(0.0), |w| State::Waiting(w.0, w.1));
        let acct = c.from.email.clone();
        self.learn_files(&acct, &msg.id, &c.files);
        self.sends.push(Sending { c: c.clone(), ctl: ctl.clone(), toast: None, at, thread, msg, archived: vec![], late: false, said: None });
        self.patch_lists(&acct);
        let (store, apis, tell, demo) = (self.store.clone(), self.apis.clone(), self.hub.teller(), self.demo);
        std::thread::spawn(move || {
            let (key, email, copy) = (c.key.clone(), c.from.email.clone(), c.clone());
            let step = |step: Step| tell(Ev::Out { key: key.clone(), step });
            let api = || apis.lock().unwrap_or_else(|e| e.into_inner()).get(&email).cloned();
            let all = std::panic::AssertUnwindSafe(|| {
                #[cfg(test)]
                assert!(c.subject != "What breaks it", "(on purpose)");
                if demo { outbox::pretend(c, &ctl, &step) } else { outbox::carry(c, fresh, &store, &ctl, &api, &step) }
            });
            if std::panic::catch_unwind(all).is_err() {
                // a bug here mustn't cost anybody their message
                let copy = Compose { out: None, ..copy };
                store.save(&copy);
                step(Step::Refused(BROKE.into(), Box::new(copy)));
            }
        });
    }

    /// What the toast of a message on its way says (there's one for each, and it changes).
    fn say(&mut self, key: &str, text: String, until: f64, undo: bool, act: Option<(String, Act)>) {
        let Some(p) = self.sends.iter().position(|s| s.c.key == key) else { return };
        let s = &self.sends[p];
        // (nothing to see yet: its button's place is kept free, so that "Undo" doesn't move away
        // when it comes)
        let there = matches!(s.at, State::Ready(_) | State::Sent(..));
        let view = (s.c.quick().is_none() && act.is_none()).then(|| (s.c.from.email.clone(), s.thread.clone().filter(|_| there).unwrap_or_default()));
        let undo = undo.then(|| UndoKind::Send(key.to_string()));
        match self.toasts.iter_mut().find(|t| Some(t.id) == s.toast) {
            Some(t) => (t.text, t.until, t.undo, t.view, t.act) = (text, until, undo, view, act),
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.toasts.push(Toast { id, text, until, undo, after: 0, view, files: vec![], act });
                self.sends[p].toast = Some(id);
            }
        }
        self.ctx.request_repaint();
    }

    fn has_toast(&self, s: &Sending) -> bool {
        self.toasts.iter().any(|t| Some(t.id) == s.toast)
    }

    /// A message on its way is a step further.
    pub fn out_step(&mut self, key: &str, step: Step) {
        // (taken back a moment ago: nobody's waiting for this)
        let Some(p) = self.sends.iter().position(|s| s.c.key == key) else { return };
        let t = now(&self.ctx);
        let acct = self.sends[p].c.from.email.clone();
        // (signed out of its account meanwhile: that's what it waits for, however far it got)
        let gone = self.idx_of(&acct).is_none();
        let s = &mut self.sends[p];
        let quick = s.c.quick();
        let done = match quick {
            Some("reaction") => "Reaction sent",
            Some(_) => "Your answer was sent",
            None => "Message sent",
        };
        match step {
            Step::Uploading(_) if gone => {}
            Step::Ready(d, _) if gone => (s.thread, s.msg.thread_id) = (Some(d.thread.clone()), d.thread),
            Step::Uploading(f) => {
                let big = s.c.size() > 1024 * 1024;
                let again = s.waits();
                s.at = State::Uploading(f);
                if self.has_toast(&self.sends[p]) && !again {
                    let text = if big && f < 1.0 { format!("Sending… {}%", (f * 100.0) as u32) } else { "Sending…".to_string() };
                    self.say(key, text, f64::INFINITY, true, None);
                }
            }
            Step::Ready(d, due) => {
                let waited = s.late;
                (s.at, s.thread) = (State::Ready(due), Some(d.thread.clone()));
                s.msg.thread_id = d.thread;
                let left = (due - now_ms()).max(0) as f64 / 1000.0;
                // (without time to take it back it's only said once it's true: Gmail can still
                // refuse it)
                if left > 0.0 && (self.has_toast(&self.sends[p]) || waited) {
                    self.say(key, done.into(), t + left + 20.0, true, None);
                }
                self.patch_lists(&acct);
            }
            Step::Waiting(why, at) => {
                // (said once for each reason, not at every try)
                let said = s.said.replace(kind(&why)) == Some(kind(&why)) && s.toast.is_some();
                (s.at, s.late) = (State::Waiting(why.clone(), at), true);
                let what = quick.unwrap_or("message");
                let outbox = Some(("Outbox".to_string(), Act::Outbox));
                if said {
                } else if signed_out(&why) {
                    if let Some(i) = self.idx_of(&acct) {
                        self.account_error(i, why);
                    }
                    self.say(key, format!("{acct} is signed out, so the {what} waits here. It's sent when you've signed in again."), t + 60.0, true, Some(("Sign in".into(), Act::SignInAs(acct))));
                } else if is_network(&why) {
                    self.say(key, format!("You're offline. The {what} is sent when there's a connection again."), t + 12.0, true, outbox);
                } else {
                    self.say(key, format!("Gmail isn't taking the {what} right now. It's tried again by itself until it's sent."), t + 12.0, true, outbox);
                }
                // (several that wait for the same thing: said once, "Outbox" has them all)
                if let Some((id, text)) = self.sends[p].toast.and_then(|id| self.toasts.iter().find(|t| t.id == id)).filter(|_| !said).map(|t| (t.id, t.text.clone())) {
                    self.toasts.retain(|t| t.id == id || t.text != text);
                }
            }
            Step::Sent(r) => {
                let starred = s.msg.has(STARRED);
                let waited = std::mem::take(&mut s.late);
                s.at = State::Sent(r.msg.clone(), t);
                let files = s.c.files.clone();
                if !r.thread.is_empty() {
                    s.msg.thread_id = r.thread.clone();
                    s.thread = Some(r.thread);
                }
                if self.has_toast(&self.sends[p]) || waited || self.sends[p].toast.is_none() {
                    self.say(key, done.into(), t + 5.0, false, None);
                }
                self.learn_files(&acct, &r.msg, &files);
                if starred {
                    let thread = self.sends[p].msg.thread_id.clone();
                    self.label_message(&acct, &thread, &[r.msg.clone()], crate::app::Change::Star);
                }
                self.sent(&acct);
            }
            Step::Elsewhere => {
                self.sends.remove(p);
                self.toast("Message sent", None);
                self.sent(&acct);
            }
            Step::Refused(why, c) => {
                let mut s = self.sends.remove(p);
                self.toasts.retain(|t| Some(t.id) != s.toast);
                self.unlist(&acct, &s.msg.id);
                self.answers_go_on(&s.msg.id, &c.answers);
                self.take_back_archive(&mut s);
                if let Some(what) = quick {
                    self.store.remove(key);
                    self.delete_draft(&acct, c.draft.clone());
                    if c.calendar.is_some() {
                        self.remember_answer(&acct, &c.answers, None);
                    }
                    self.toast(format!("Your {what} wasn't sent. {}", plain(&why)), None);
                    return;
                }
                let to = c.to_names();
                let id = self.reopen(Compose { ui: s.c.ui.clone(), ..*c });
                let focus = if why.contains("header") || why.contains("ecipient") { 1 } else { 3 };
                self.back_to = Some((id, focus));
                self.popup = Some(Popup::Error { title: "Your message wasn't sent".into(), text: format!("{}\n\nThe message is open again, so nothing is lost.", plain(&why)) });
                self.not_sent(id, &to, &plain(&why));
            }
        }
        self.ctx.request_repaint();
    }

    /// A message that was to be sent is open again. Says so with a notification, if the window
    /// isn't in front (or is closed by now: see [`App::finish`]).
    pub fn not_sent(&mut self, id: u64, to: &str, why: &str) {
        if self.leaving {
            self.unsent.retain(|u| u.0 != id);
            self.unsent.push((id, why.to_string()));
            // (what's in it is saved at once, like the others)
            self.composes.iter_mut().filter(|c| c.id == id).for_each(|c| c.closing = true);
        } else if !self.demo && !self.ctx.input(|i| i.focused) {
            let title = self.composes.iter().find(|c| c.id == id).map(|c| c.title()).unwrap_or_default();
            crate::notify::tell(&format!("Your message to {to} wasn't sent"), &format!("{title}\n{why}"));
        }
    }

    /// A message went out: Gmail's own copy of it is looked for right away.
    fn sent(&mut self, acct: &str) {
        self.patch_lists(acct);
        if let Some(i) = self.idx_of(acct) {
            self.look(i);
        }
    }

    /// "Undo" of a message that was sent a moment ago.
    pub fn unsend(&mut self, key: &str) {
        let Some(p) = self.sends.iter().position(|s| s.c.key == key) else { return };
        let mut c = self.sends[p].c.clone();
        if !self.sends[p].ctl.stop(&mut c, &self.store) {
            self.toast("It's too late to undo: the message is already on its way.", None);
            return;
        }
        let mut s = self.sends.remove(p);
        self.toasts.retain(|t| Some(t.id) != s.toast);
        self.unlist(&c.from.email, &s.msg.id);
        self.answers_go_on(&s.msg.id, &c.answers);
        self.take_back_archive(&mut s);
        if let Some(what) = c.quick() {
            self.store.remove(key);
            if c.calendar.is_some() {
                self.remember_answer(&c.from.email, &c.answers, None);
            }
            self.delete_draft(&c.from.email, c.draft);
            self.toast(if what == "reaction" { "Reaction removed." } else { "Your answer wasn't sent." }, None);
            return;
        }
        // (the copy on disk has just been written)
        c.kept = true;
        self.reopen(c);
        self.toast("Sending undone.", None);
    }

    fn take_back_archive(&mut self, s: &mut Sending) {
        let said = self.toasts.len();
        for u in std::mem::take(&mut s.archived) {
            self.undo_one(Some(u));
        }
        self.toasts.truncate(said);
    }

    /// Tries everything again that waits for a connection or for signing in.
    pub fn try_again(&mut self, acct: &str) {
        for s in self.sends.iter_mut().filter(|s| s.c.from.email == acct && s.waits()) {
            s.ctl.again();
            // (one from before signing out may only be waiting for its time for "Undo" to be over)
            if matches!(&s.at, State::Waiting(e, _) if signed_out(e)) {
                s.at = State::Uploading(0.0);
            }
        }
        for c in self.composes.iter_mut().filter(|c| c.from.email == acct) {
            c.ui.retry_at = 0.0;
        }
    }

    /// Somebody signed out of this account: what isn't sent yet waits for signing in now, not for
    /// the connection, and not for the time for "Undo" to be over. (Nothing more is said about it:
    /// one was asked before.)
    pub fn wait_for_sign_in(&mut self, acct: &str) {
        let why = crate::auth::REAUTH;
        for s in self.sends.iter_mut().filter(|s| s.c.from.email == acct && !matches!(s.at, State::Sent(..))) {
            if s.waits() {
                s.ctl.again();
            }
            (s.at, s.said, s.late) = (State::Waiting(why.into(), 0), Some(kind(why)), true);
            self.toasts.retain(|t| Some(t.id) != s.toast);
        }
    }

    pub fn try_now(&mut self, key: &str) {
        if let Some(s) = self.sends.iter_mut().find(|s| s.c.key == key) {
            s.ctl.again();
            s.at = State::Uploading(0.0);
        }
    }

    /// Messages that have been sent for a while are in Gmail's own lists by now.
    pub fn forget_sent(&mut self, t: f64) {
        if self.demo {
            return;
        }
        let open = self.open.clone();
        self.sends.retain(|s| !matches!(s.at, State::Sent(_, at) if t - at > 60.0 && (s.thread != open || t - at > 600.0)));
    }

    // -------------------------------------------------------------- in lists and conversations

    /// Messages on their way get their place in every list of the account (see [`patch`]).
    pub fn patch_lists(&mut self, acct: &str) {
        let Some(i) = self.idx_of(acct) else { return };
        for (folder, l) in self.accts[i].lists.iter_mut().filter(|l| l.1.loaded) {
            patch(&self.sends, &self.gone, acct, folder, l.page == 0, &mut l.threads);
        }
    }

    /// Takes a message out of the lists again that wasn't sent after all.
    fn unlist(&mut self, acct: &str, msg: &str) {
        let Some(i) = self.idx_of(acct) else { return };
        for l in self.accts[i].lists.values_mut() {
            l.threads.iter_mut().for_each(|r| r.messages.retain(|m| m.id != msg));
            l.threads.retain(|r| !r.messages.is_empty());
        }
        self.expanded.remove(msg);
        self.bodies.remove(msg);
        if i == self.cur && !self.demo {
            let page = self.list().map_or(0, |l| l.page);
            self.load_list(page, true);
        }
    }

    /// A conversation as it's shown: with the messages that are on their way, and without drafts
    /// that are being written, sent or were discarded.
    pub fn shown_thread(&mut self, id: &str) -> Option<Arc<Thread>> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let a = self.accts.get(self.cur)?;
        let me = &a.info.email;
        let base = a.threads.get(id);
        let bin = self.bin().filter(|_| !self.show_hidden);
        let away = |m: &Message| bin.zip(base).is_some_and(|(b, t)| t.away(b)(m));
        let mine = |m: &Message| m.has(DRAFT) && (self.composes.iter().any(|c| c.draft.is_message(&m.id)) || self.sends.iter().any(|s| s.c.draft.is_message(&m.id)) || self.gone.iter().any(|g| g.is_message(&m.id)));
        let mut there: Vec<&Message> = base.iter().flat_map(|t| t.messages.iter()).filter(|m| !mine(m)).collect();
        let real = |s: &Sending| matches!(&s.at, State::Sent(id, _) if there.iter().any(|m| m.id == *id));
        let out: Vec<&Sending> = self.sends.iter().filter(|s| s.c.from.email == *me && s.thread.as_deref() == Some(id) && !real(s)).collect();
        if base.is_none() && out.is_empty() {
            return None;
        }
        // deleted messages are only shown in the trash, or when asked for
        // (discarded drafts aren't worth a word)
        let hidden = there.iter().filter(|m| away(m) && !m.has(DRAFT)).count();
        there.retain(|m| !away(m));
        // (what a message says never changes, so it's only put together again when one comes,
        // goes or gets another label)
        let mut h = DefaultHasher::new();
        (id, me, base.map(|t| &t.subject), hidden).hash(&mut h);
        there.iter().copied().chain(out.iter().map(|s| &s.msg)).for_each(|m| (&m.id, &m.labels).hash(&mut h));
        let print = h.finish();
        if let Some((p, t)) = &self.shown {
            if *p == print {
                return Some(t.clone());
            }
        }
        // (a conversation without anything in it doesn't know its subject)
        let subject = base.filter(|t| !t.messages.is_empty() || out.is_empty()).map_or_else(|| out[0].c.subject.clone(), |t| t.subject.clone());
        let messages = there.into_iter().chain(out.into_iter().map(|s| &s.msg)).cloned().collect();
        let t = Arc::new(Thread { id: id.to_string(), subject, messages, hidden, ..Default::default() });
        self.shown = Some((print, t.clone()));
        Some(t)
    }

    /// A message of the account on screen: from a loaded conversation, one on its way, or a mail
    /// that's a file and open in the viewer.
    pub fn message(&self, id: &str) -> Option<&Message> {
        if id.starts_with("eml:") {
            return self.viewed.message(id);
        }
        let sent = self.sends.iter().map(|s| &s.msg).find(|m| m.id == id);
        sent.or_else(|| self.acct()?.threads.values().flat_map(|t| t.messages.iter()).find(|m| m.id == id))
    }

    /// A file of a message that's on its way: it's here, not in Gmail.
    pub fn part_of(&self, msg: &str, att: &str) -> Option<Part> {
        self.sends.iter().find(|s| s.msg.id == msg)?.c.files.iter().find(|f| f.id.to_string() == att).cloned()
    }

    /// Gmail's copy of a conversation came: messages it has now don't need their stand-ins.
    pub fn settle(&mut self, t: &Thread) {
        let mut done = vec![];
        self.sends.retain(|s| {
            let here = matches!(&s.at, State::Sent(id, _) if t.messages.iter().any(|m| m.id == *id));
            if let (true, State::Sent(id, _)) = (here, &s.at) {
                done.push((s.msg.id.clone(), id.clone()));
            }
            !here
        });
        let now = now(&self.ctx);
        for (old, new) in done {
            if self.expanded.remove(&old) {
                self.expanded.insert(new.clone());
            }
            self.bodies.remove(&old);
            // it was answered while it was still on its way: now it has a name others know, too
            let real = t.messages.iter().find(|m| m.id == new);
            for c in self.composes.iter_mut().filter(|c| c.answers == old) {
                c.answers_to(real);
                c.answers = new.clone();
                if c.thread.is_none() {
                    c.thread = Some(t.id.clone());
                }
                if !c.untouched() {
                    c.touch(now);
                }
            }
        }
    }

    /// A message isn't sent after all. What's being written in answer to it answers what that one
    /// did.
    fn answers_go_on(&mut self, was: &str, to: &str) {
        self.composes.retain(|c| c.answers != was || !c.untouched());
        self.composes.iter_mut().filter(|c| c.answers == was).for_each(|c| c.answers = to.to_string());
    }

    /// The star of a message that's on its way: Gmail gets to know of it when it has the message.
    pub fn star_sending(&mut self, msg: &str, on: bool) {
        let Some(s) = self.sends.iter_mut().find(|s| s.msg.id == msg) else { return };
        s.msg.labels.retain(|l| l != STARRED);
        if on {
            s.msg.labels.push(STARRED.into());
        }
        if let State::Sent(id, _) = &s.at {
            let (acct, thread, id) = (s.c.from.email.clone(), s.msg.thread_id.clone(), id.clone());
            self.label_message(&acct, &thread, &[id], if on { crate::app::Change::Star } else { crate::app::Change::Unstar });
        }
    }

    /// How a message that isn't sent yet is doing, for its place in the conversation: (text,
    /// whether something's wrong).
    pub fn out_state(&self, msg: &str) -> Option<(String, bool)> {
        let s = self.sends.iter().find(|s| s.msg.id == msg)?;
        match &s.at {
            State::Uploading(f) if s.c.size() > 1024 * 1024 => Some((format!("Sending… {}%", (f * 100.0) as u32), false)),
            State::Uploading(_) => Some(("Sending…".into(), false)),
            State::Waiting(why, _) => Some((format!("Not sent yet. {} It's sent as soon as that's over.", plain(why)), true)),
            State::Ready(_) | State::Sent(..) => None,
        }
    }

    // -------------------------------------------------------------- the outbox

    /// "Outbox": the messages that couldn't go yet, and why.
    pub fn outbox_ui(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let pal = self.pal;
        ui.set_width(520.0);
        ui.label(RichText::new("Outbox").font(font(20.0)).color(pal.text));
        ui.add_space(4.0);
        let all: Vec<(String, String, String, String, State)> = self
            .sends
            .iter()
            .filter(|s| !matches!(s.at, State::Sent(..)))
            .map(|s| {
                let at = match &s.at {
                    State::Uploading(f) => State::Uploading(*f),
                    State::Waiting(e, t) => State::Waiting(e.clone(), *t),
                    _ => State::Ready(0),
                };
                (s.c.key.clone(), s.c.to_names(), s.c.title(), s.c.from.email.clone(), at)
            })
            .collect();
        if all.is_empty() {
            ui.label(RichText::new("Everything is sent.").color(pal.dim));
        } else {
            ui.label(crate::bidi::wt(ui, RichText::new("These messages are kept on this PC and sent as soon as possible, also when the window is closed.").size(13.0).color(pal.dim)));
        }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (key, to, title, from, at) in all {
                ui.add_space(8.0);
                crate::widgets::hline(ui, pal.line);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 170.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let w = ui.available_width();
                        for (text, f, c) in [(format!("To: {to}"), bold(14.0), pal.text), (title, font(14.0), pal.text)] {
                            let g = crate::bidi::truncated(ui.painter(), text, f, c, w);
                            let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), egui::Sense::hover());
                            ui.painter().galley(r.min, g, c);
                        }
                        let (state, wrong) = match &at {
                            State::Uploading(_) | State::Sent(..) => ("Sending…".to_string(), false),
                            State::Ready(_) => ("Goes out in a moment".into(), false),
                            State::Waiting(e, at) if signed_out(e) => (format!("{from} is signed out"), *at > 0),
                            State::Waiting(e, at) => {
                                let secs = (at - now_ms()).max(0) / 1000;
                                (format!("{} Next try in {}.", plain(e), if secs < 100 { format!("{secs} s") } else { format!("{} min", (secs + 59) / 60) }), true)
                            }
                        };
                        ui.label(crate::bidi::wt(ui, RichText::new(state).size(12.0).color(if wrong { pal.red } else { pal.dim })));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Edit").clicked() {
                            self.acts.push(Act::Unsend(key.clone()));
                            *keep = false;
                        }
                        match &at {
                            State::Waiting(e, _) if signed_out(e) => {
                                if pill(ui, "Sign in", None, pal.accent, pal.accent_text).clicked() {
                                    self.acts.push(Act::SignInAs(from.clone()));
                                    *keep = false;
                                }
                            }
                            State::Waiting(..) => {
                                if pill(ui, "Try now", None, pal.accent, pal.accent_text).clicked() {
                                    self.try_now(&key);
                                }
                            }
                            _ => {}
                        }
                    });
                });
            }
        });
        ui.add_space(16.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if ui.button("Close").clicked() {
                *keep = false;
            }
        });
        // (the seconds count down)
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    // -------------------------------------------------------------- drafts

    /// Saves what's being written: on this PC a moment after typing stops, in Gmail soon after.
    pub fn autosave(&mut self) {
        let t = now(&self.ctx);
        let demo = self.demo;
        let mut gone = vec![];
        let mut jobs = vec![];
        let mut wake = f64::INFINITY;
        let open = self.open.clone();
        for c in &mut self.composes {
            // (a reply whose conversation was left is saved right away, like in Gmail)
            let left = c.closing || c.inline && c.thread != open;
            let Some(since) = c.dirty_since else {
                // (a file that's still being read belongs to it)
                if c.closing && !c.saving && c.ui.loading == 0 {
                    gone.push(c.id);
                }
                continue;
            };
            if c.is_blank() && !c.draft.exists() && !c.saving {
                self.store.remove(&c.key);
                (c.dirty_since, c.ui.unsaved_since, c.kept) = (None, None, false);
                continue;
            }
            let first = *c.ui.unsaved_since.get_or_insert(since.max(t));
            // a copy on disk, also in the middle of a long stretch of typing
            if !c.kept {
                if t - since > 0.7 || t - c.ui.kept_at > 3.0 || left {
                    (c.kept, c.ui.kept_at) = (true, t);
                    self.store.save(c);
                } else {
                    wake = wake.min(since + 0.75);
                }
            }
            // the draft in Gmail: when typing pauses, or after 10 seconds of it
            if c.saving || c.ui.loading > 0 && !c.closing {
                continue;
            }
            let mut due = if left { t } else { (since + 2.5).min(first + 10.0) };
            if c.size() > 2 * 1024 * 1024 && c.ui.saved_at > 0.0 && !left {
                // (big files are uploaded again every time)
                due = due.max(c.ui.saved_at + 30.0);
            }
            due = due.max(c.ui.retry_at);
            if t < due {
                wake = wake.min(due);
                continue;
            }
            (c.dirty_since, c.ui.unsaved_since, c.saving) = (None, None, true);
            c.saved_note = "Saving…".into();
            jobs.push((c.id, c.draft.ticket(), c.clone()));
        }
        for (id, ticket, mut c) in jobs {
            if demo {
                let print = c.print();
                c.draft.pretend(print, &c.key);
                self.hub.send_now(Ev::Draft { compose: id, print, files: vec![], res: Ok(c.draft.get()) });
                continue;
            }
            let api = self.api_of(&c.from.email);
            self.hub.must(move || {
                let missing: Vec<u64> = c.files.iter().filter(|f| f.from.is_some()).map(|f| f.id).collect();
                let res = api.ok_or_else(|| crate::auth::REAUTH.to_string()).and_then(|api| {
                    c.finish_files(&api)?;
                    c.draft.save(&api, ticket, c.print(), || crate::mime::build(&c.as_draft()), c.thread.as_deref(), &|_| {})
                });
                let files = c.files.iter().filter(|f| f.from.is_none() && missing.contains(&f.id)).map(|f| (f.id, f.data.clone())).collect();
                Ev::Draft { compose: id, print: c.print(), files, res }
            });
        }
        // (what was to be sent opens again: see `finish`)
        gone.retain(|id| !self.leaving || !self.unsent.iter().any(|u| u.0 == *id));
        for id in gone {
            self.closed(id);
        }
        if wake.is_finite() {
            self.ctx.request_repaint_after(Duration::from_secs_f64((wake - t).max(0.05)));
        }
    }

    /// Gmail's answer to a saved draft.
    pub fn draft_saved(&mut self, id: u64, files: Vec<(u64, Arc<Vec<u8>>)>, res: Result<Option<crate::api::DraftRef>, String>) {
        let t = now(&self.ctx);
        // (it may have been sent or discarded meanwhile: the draft's `Slot` knows)
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        c.saving = false;
        for (part, bytes) in files {
            c.got_file(part, bytes);
        }
        match res {
            Ok(d) => {
                c.saved_note = "Draft saved".into();
                (c.ui.saved_at, c.ui.retry_at) = (t, 0.0);
                if c.dirty_since.is_none() {
                    // it's in Gmail, all of it: the copy here has done its job
                    self.store.remove(&c.key);
                    c.kept = false;
                }
                let (acct, files, subject) = (c.from.email.clone(), c.files.clone(), c.subject.clone());
                if let Some(d) = d {
                    // the conversation's row says so at once
                    let meta = MsgMeta {
                        id: d.msg.clone(),
                        from_name: c.from.name.clone(),
                        from_email: acct.clone(),
                        to: header(&c.to.list),
                        date: d.at,
                        labels: vec![DRAFT.into()],
                        file: files.iter().any(|f| f.is_file()),
                        snippet: c.snippet(),
                    };
                    let slot = c.draft.clone();
                    if let Some(i) = self.idx_of(&acct) {
                        for l in self.accts[i].lists.values_mut().filter(|l| l.loaded) {
                            for r in l.threads.iter_mut().filter(|r| r.id == d.thread) {
                                r.messages.retain(|m| !slot.is_message(&m.id));
                                if r.messages.is_empty() {
                                    (r.subject, r.snippet) = (subject.clone(), meta.snippet.clone());
                                }
                                r.messages.push(meta.clone());
                                r.attachment = r.messages.iter().any(|m| m.file);
                            }
                        }
                    }
                    self.learn_files(&acct, &d.msg, &files);
                }
                if self.folder == Folder::Label(DRAFT.into()) && self.idx_of(&acct) == Some(self.cur) && !self.demo {
                    self.load_list(self.list().map_or(0, |l| l.page), true);
                }
            }
            Err(e) => {
                c.dirty_since = Some(c.dirty_since.unwrap_or(t));
                c.ui.retry_at = t + if is_network(&e) { 10.0 } else { 30.0 };
                c.saved_note = if is_network(&e) {
                    "Offline: saved on this PC".into()
                } else if signed_out(&e) {
                    "Signed out: saved on this PC".into()
                } else if crate::api::is_temporary(&e) {
                    // (it's tried again in a moment)
                    "Saved on this PC for now".into()
                } else {
                    format!("Saved on this PC. {}", plain(&e))
                };
                if c.closing && !std::mem::replace(&mut c.ui.told, true) {
                    let why = plain(&e);
                    self.toast(format!("{why} Your draft is kept on this PC until it can be saved in Gmail."), None);
                }
            }
        }
    }

    /// A closed message is saved: it's gone from here.
    fn closed(&mut self, id: u64) {
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        let c = self.composes.remove(p);
        self.store.remove(&c.key);
        if !c.inline && !c.is_blank() {
            self.toast("Draft saved.", None);
        }
    }

    /// Closes a message's window; what was written is saved.
    pub fn close_compose(&mut self, id: u64) {
        let t = now(&self.ctx);
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        let c = &mut self.composes[p];
        let was = c.print();
        people::finish_all(&self.accts, c);
        if c.print() != was {
            c.touch(t);
        }
        let loading = c.ui.loading > 0;
        if c.untouched() || c.is_blank() && !c.draft.exists() && !c.saving && !loading {
            let c = self.composes.remove(p);
            self.store.remove(&c.key);
            return;
        }
        // nothing is left in it: neither is a draft
        if c.is_blank() && !c.saving && !loading {
            self.discard(id);
            return;
        }
        c.closing = true;
        c.ui.retry_at = 0.0;
        if c.dirty_since.is_none() && !c.saving && !loading {
            self.closed(id);
        }
    }

    /// Throws a message away (with "Undo").
    pub fn discard(&mut self, id: u64) {
        if let Some(u) = self.throw_away(id) {
            self.toast("Draft discarded", Some(u));
        }
    }

    /// Returns how to take it back, if there was anything in it.
    fn throw_away(&mut self, id: u64) -> Option<UndoKind> {
        let p = self.composes.iter().position(|c| c.id == id)?;
        let mut c = self.composes.remove(p);
        self.store.remove(&c.key);
        let nothing = c.untouched() || c.is_blank() && !c.draft.exists() && !c.saving;
        self.delete_draft(&c.from.email.clone(), std::mem::take(&mut c.draft));
        (!nothing && !c.is_blank()).then(|| UndoKind::Discard(Box::new(c)))
    }

    /// "Discard drafts": the drafts in these conversations go, and nothing else of them.
    pub fn discard_drafts(&mut self, ids: Vec<String>) {
        let home = Folder::Label(DRAFT.into());
        self.after_leaving(&ids);
        // (they aren't sent later either)
        let timed = self.unschedule(&ids);
        let mut undos: Vec<UndoKind> = if timed.is_empty() { vec![] } else { vec![UndoKind::Reschedule(timed)] };
        let (mut n, mut alone) = (0, vec![]);
        self.all_matching = false;
        for (i, ids) in self.by_owner(&ids) {
            let acct = self.accts[i].info.email.clone();
            // (the ones in conversations with other messages, each with its conversation)
            let mut inside = vec![];
            // (the ones on other pages, after "Select all conversations")
            let (ids, far): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| self.accts[i].knows(id));
            far.iter().for_each(|id| _ = self.selected.remove(id));
            n += far.len();
            undos.extend(self.change_far(i, far, Some(DRAFT), &[TRASH.into()], &[], "discard the drafts"));
            for id in ids {
                self.selected.remove(&id);
                let Some(row) = self.accts[i].row(&id).cloned() else { continue };
                let has = |m: &MsgMeta, l: &str| m.labels.iter().any(|x| x == l);
                let mut drafts: Vec<String> = row.messages.iter().filter(|m| has(m, DRAFT) && !has(m, TRASH) && !m.id.starts_with("out:")).map(|m| m.id.clone()).collect();
                let rest = row.messages.len() - drafts.len();
                n += drafts.len();
                // one that's open closes, too
                drafts.retain(|d| match self.composes.iter().find(|c| c.draft.is_message(d)).map(|c| c.id) {
                    Some(open) => {
                        undos.extend(self.throw_away(open));
                        false
                    }
                    None => true,
                });
                if drafts.is_empty() {
                    continue;
                }
                if rest == 0 {
                    alone.push(id);
                    continue;
                }
                let rows = self.accts[i].lists.get(&home).map(|l| l.threads.iter().enumerate().filter(|(_, t)| t.id == id).map(|(k, t)| (k, t.clone())).collect()).unwrap_or_default();
                self.accts[i].drop_from(&home, &[id.clone()]);
                undos.push(UndoKind::Rows { acct: acct.clone(), folder: home.clone(), rows });
                inside.extend(drafts.into_iter().map(|d| (d, id.clone())));
            }
            self.label_messages(&acct, &inside, crate::app::Change::Trash);
            // (an answer from just before doesn't bring their rows back)
            inside.iter().for_each(|m| _ = self.kept.remove(&m.1));
            if !inside.is_empty() {
                undos.push(UndoKind::Messages { acct, ids: inside, add: vec![TRASH.into()], remove: vec![] });
            }
        }
        undos.extend(self.bin_them(&alone));
        if n > 0 {
            self.toast(if n == 1 { "Draft discarded".to_string() } else { format!("{} drafts discarded", crate::widgets::thousands(n as u32)) }, (!undos.is_empty()).then_some(UndoKind::Many(undos)));
        }
    }

    /// "Forward as attachment": a new message with these mails as files. It gets a window for
    /// each account they're from.
    pub fn forward_as_file(&mut self, ids: Vec<String>) {
        if self.all_matching && ids.len() > self.thread_ids_in_view().len() {
            self.toast(format!("{} conversations are too many for one message. Please select some of them.", crate::widgets::thousands(ids.len() as u32)), None);
            return;
        }
        let bin = self.bin();
        for (i, ids) in self.by_owner(&ids) {
            let Some(a) = self.accts.get(i) else { continue };
            let info = a.info.clone();
            let mut files = vec![];
            for id in &ids {
                let mails: Vec<(String, Vec<String>)> = match (a.threads.get(id), a.row(id)) {
                    (Some(t), _) => t.messages.iter().map(|m| (m.id.clone(), m.labels.clone())).collect(),
                    (_, Some(r)) => r.messages.iter().map(|m| (m.id.clone(), m.labels.clone())).collect(),
                    _ => continue,
                };
                let subject = a.row(id).map(|r| r.subject.clone()).or_else(|| Some(a.threads.get(id)?.subject.clone())).unwrap_or_default();
                let is = |l: &[String], x: &str| l.iter().any(|y| y == x);
                for (m, l) in mails {
                    if m.starts_with("out:") || is(&l, DRAFT) || bin.is_some_and(|b| is(&l, TRASH) != b) {
                        continue;
                    }
                    let mut f = Part::new(&crate::mime::eml_name(&subject), "message/rfc822", vec![]);
                    if self.demo {
                        f.data = Arc::new(format!("Subject: {subject}\r\n\r\n").into_bytes());
                        f.size = 2_400;
                    } else {
                        f.from = Some((m, crate::api::WHOLE.into()));
                    }
                    files.push(f);
                }
            }
            if files.is_empty() {
                continue;
            }
            let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
            let mut c = Compose::new(self.next_id, &info, &sig);
            c.files = files;
            c.touch(now(&self.ctx));
            self.open_window(c);
        }
        self.selected.clear();
        self.all_matching = false;
    }

    /// A discarded message comes back, as a new draft.
    pub fn undiscard(&mut self, mut c: Compose) {
        c.draft = Slot::default();
        c.key = format!("{:016x}", crate::mime::random());
        self.reopen(c);
        self.toast("Draft restored.", None);
    }

    /// Deletes a draft in Gmail, also one that's still being saved, and takes it off the screen.
    pub fn delete_draft(&mut self, acct: &str, draft: Slot) {
        draft.discard();
        self.gone.push(draft.clone());
        if self.gone.len() > 40 {
            self.gone.remove(0);
        }
        self.patch_lists(acct);
        let Some(api) = self.api_of(acct).filter(|_| !self.demo) else { return };
        self.hub.must(move || {
            for pause in [0, 1, 3, 6] {
                std::thread::sleep(Duration::from_secs(pause));
                match draft.delete(&api) {
                    Err(e) if is_temporary(&e) => {}
                    _ => break,
                }
            }
            Ev::Nothing
        });
    }

    /// Answers nothing was written in go when their conversation is left.
    pub fn drop_unused(&mut self) {
        let (open, me) = (self.open.clone(), self.me());
        let away = |c: &Compose| c.inline && !(c.thread.is_some() && c.thread == open && c.from.email == me);
        self.composes.retain(|c| !(away(c) && c.untouched()));
        // the others stay as they are for when it's opened again, up to a point
        let saved: Vec<u64> = self.composes.iter().filter(|c| away(c) && c.dirty_since.is_none() && !c.saving).map(|c| c.id).collect();
        if saved.len() > 30 {
            self.composes.retain(|c| c.id != saved[0]);
        }
    }

    // -------------------------------------------------------------- starting and closing

    /// Goes on with what wasn't sent or saved when the app last closed. `acct`: only that
    /// account's (it has just been signed in to).
    pub fn restore(&mut self, acct: Option<&str>) {
        let here = |c: &Compose, app: &App| app.composes.iter().any(|x| x.key == c.key) || app.sends.iter().any(|x| x.c.key == c.key);
        // (those of an account that's signed out stay on disk for when it's back)
        let left: Vec<Compose> = self.store.all().into_iter().filter(|c| self.idx_of(&c.from.email).is_some() && acct.is_none_or(|a| c.from.email == a) && !here(c, self)).collect();
        let open = left.iter().filter(|c| c.out.is_none() && !c.closing).count();
        for mut c in left {
            c.id = self.next_id;
            self.next_id += 1;
            if c.out.is_some() {
                self.take_along(c, false);
                continue;
            }
            (c.inline, c.saving, c.focus, c.kept, c.dirty_since) = (false, false, 0, true, Some(0.0));
            c.minimized = open > 2;
            c.saved_note = "Restored".into();
            let id = c.id;
            self.composes.push(c);
            self.fetch_missing(id);
        }
        match open {
            0 => {}
            1 => {
                self.toast("A message wasn't sent or saved last time. Here it is again.", None);
            }
            n => {
                self.toast(format!("{n} messages weren't sent or saved last time. Here they are again."), None);
            }
        }
    }

    /// The window is closed: everything that was sent goes out now, and what was being written is
    /// saved. What can't be done (offline, say) stays on disk: the notifier sends it, and the
    /// rest is open again at the next start.
    pub fn finish(&mut self) {
        let t = now(&self.ctx);
        self.leaving = true;
        // (sent already, but a file was still being read)
        self.unsent = self.composes.iter().filter(|c| c.ui.send_after).map(|c| (c.id, String::new())).collect();
        for c in &mut self.composes {
            let was = c.print();
            people::finish_all(&self.accts, c);
            if c.print() != was {
                c.touch(t);
            }
            (c.closing, c.ui.retry_at) = (true, 0.0);
        }
        self.composes.retain(|c| !c.untouched());
        // big files on a slow connection get the time they need
        let bytes: usize = self.sends.iter().map(|s| s.c.size()).chain(self.composes.iter().filter(|c| c.dirty_since.is_some()).map(|c| c.size())).sum();
        let end = Instant::now() + Duration::from_secs(60 + bytes as u64 / 50_000);
        let mut off = std::collections::HashSet::new();
        loop {
            for s in &mut self.sends {
                if off.insert(s.c.key.clone()) {
                    s.ctl.hurry();
                    if s.waits() {
                        s.at = State::Uploading(0.0); // one more try
                    }
                }
            }
            let idle = self.hub.busy.load(SeqCst) == 0;
            while let Ok(ev) = self.hub.rx.try_recv() {
                self.answer(ev);
            }
            self.apply();
            self.autosave();
            // (an answer can start something new, like fetching a file whose place was just picked,
            // or putting a new label on the mail it was made for)
            let busy = !idle || self.hub.busy.load(SeqCst) > 0;
            let sending = self.sends.iter().any(|s| matches!(s.at, State::Uploading(_) | State::Ready(_)));
            let saving = self.composes.iter().any(|c| c.saving || c.dirty_since.is_some() && c.ui.retry_at <= t);
            if !(busy || sending || saving) || Instant::now() > end {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // what couldn't be sent is open again at the next start
        let mut unsent = std::mem::take(&mut self.unsent);
        unsent.retain(|u| self.composes.iter().any(|c| c.id == u.0));
        for (id, why) in &unsent {
            let Some(c) = self.composes.iter_mut().find(|c| c.id == *id) else { continue };
            (c.closing, c.inline) = (false, false);
            self.store.save(c);
            if !self.demo {
                crate::notify::tell(&format!("Your message to {} wasn't sent", c.to_names()), format!("{}\n{why}\nIt's open again when you start gmail-rs.", c.title()).replace("\n\n", "\n").as_str());
            }
        }
        self.store.flush();
        if self.demo || crate::sys::headless() {
            return;
        }
        let waiting = self.sends.iter().filter(|s| !matches!(s.at, State::Sent(..))).count();
        let kept = self.composes.iter().filter(|c| c.dirty_since.is_some() && !unsent.iter().any(|u| u.0 == c.id)).count();
        if waiting > 0 {
            // (it runs for that alone if it has to)
            crate::notify::set_autostart(true);
            crate::notify::start_agent();
            crate::notify::poke_agent();
            let (what, they) = if waiting == 1 { ("A message is".to_string(), "It goes") } else { (format!("{waiting} messages are"), "They go") };
            crate::notify::tell(&format!("{what} still waiting to be sent"), &format!("{they} out in the background as soon as there's a connection."));
        }
        if kept > 0 {
            let (what, they) = if kept == 1 { ("A draft isn't".to_string(), "It's") } else { (format!("{kept} drafts aren't"), "They're") };
            crate::notify::tell(&format!("{what} saved in Gmail yet"), &format!("{they} kept on this PC and open again when you start gmail-rs."));
        }
    }
}
