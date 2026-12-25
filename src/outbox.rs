//! Getting a message out: for sure, and only once.
//!
//! A click on "Send" puts the message on disk first (keep.rs). Then one thread takes it all the
//! way: it saves it in Gmail as a draft, waits out the time for "Undo", and asks Gmail to send
//! that draft. Offline, signed out or with trouble at Gmail's end it waits and tries again,
//! however long that takes, and the background notifier (notify.rs) goes on with it when the
//! window is closed. A draft that was sent is gone from Drafts, so even when the answer gets
//! lost on the way it can be found out what became of it: nothing goes out twice, and nothing is
//! taken for sent that wasn't.

use crate::api::{Api, DraftRef, SentRef, is_gone, is_temporary};
use crate::compose::Compose;
use crate::keep::{Saving, Store};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// (a thread that panicked holding it hasn't left anything half done in here)
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Nothing goes until the user signs in to this account again.
pub fn signed_out(e: &str) -> bool {
    e == crate::auth::REAUTH || e == crate::api::API_OFF || e.contains("invalid_grant")
}

// ------------------------------------------------------------------ the draft

/// The draft in Gmail that a message is saved as. Everything that saves, sends or deletes it
/// shares this one, and takes turns: there's never a second draft of one message, and an older
/// text never replaces a newer one.
#[derive(Clone, Default)]
pub struct Slot(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// held while Gmail is saving or deleting it
    turn: Mutex<()>,
    at: Mutex<At>,
}

#[derive(Default)]
struct At {
    /// (without an id: only its message is known, as for a draft opened from a conversation)
    draft: Option<DraftRef>,
    /// the messages it has been in its conversation; every save makes a new one
    was: Vec<String>,
    /// what Gmail has ([`Compose::print`])
    holds: Option<u64>,
    /// saves are numbered when they're asked for: the last number given, and the last one saved
    given: u64,
    saved: u64,
    /// discarded: a save that's still on its way must not bring it back
    dropped: bool,
}

impl Serialize for Slot {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.get().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Slot {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            /// (just its id, before 0.4)
            Old(String),
            New(DraftRef),
        }
        let draft = Option::<Saved>::deserialize(d)?.map(|s| match s {
            Saved::Old(id) => DraftRef { id, ..Default::default() },
            Saved::New(d) => d,
        });
        Ok(Slot::from(draft))
    }
}

impl From<Option<DraftRef>> for Slot {
    fn from(draft: Option<DraftRef>) -> Slot {
        let was = draft.iter().map(|d| d.msg.clone()).filter(|m| !m.is_empty()).collect();
        Slot(Arc::new(Shared { at: Mutex::new(At { draft, was, ..Default::default() }), ..Default::default() }))
    }
}

impl Slot {
    /// The draft that's shown as this message.
    pub fn of_message(msg: &str) -> Slot {
        Slot::from(Some(DraftRef { msg: msg.into(), ..Default::default() }))
    }

    pub fn get(&self) -> Option<DraftRef> {
        lock(&self.0.at).draft.clone()
    }

    pub fn exists(&self) -> bool {
        lock(&self.0.at).draft.is_some()
    }

    /// Whether these two are the same message's.
    pub fn same(&self, other: &Slot) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Whether this message is (or was) the draft: it's not shown next to the one being written.
    pub fn is_message(&self, msg: &str) -> bool {
        lock(&self.0.at).was.iter().any(|m| m == msg)
    }

    /// Whether Gmail has exactly this ([`Compose::print`]).
    pub fn holds(&self, print: u64) -> bool {
        lock(&self.0.at).holds == Some(print)
    }

    /// A number for a save, to be taken when its text is.
    pub fn ticket(&self) -> u64 {
        let mut at = lock(&self.0.at);
        at.given += 1;
        at.given
    }

    /// The draft's id, looked up if only its message is known. (On a turn.)
    fn id(&self, api: &Api) -> Result<Option<String>, String> {
        match self.get() {
            Some(d) if d.id.is_empty() => {
                let id = api.draft_for_message(&d.msg)?;
                let mut at = lock(&self.0.at);
                at.draft = id.clone().map(|id| DraftRef { id, ..d });
                Ok(id)
            }
            d => Ok(d.map(|d| d.id)),
        }
    }

    /// Saves the message, unless Gmail has it already or got a newer one meanwhile. None: it was
    /// discarded.
    pub fn save(&self, api: &Api, ticket: u64, print: u64, raw: impl FnOnce() -> Vec<u8>, thread: Option<&str>, progress: &dyn Fn(f32)) -> Result<Option<DraftRef>, String> {
        let _turn = lock(&self.0.turn);
        {
            let at = lock(&self.0.at);
            if at.dropped {
                return Ok(None);
            }
            if ticket < at.saved || at.holds == Some(print) {
                return Ok(at.draft.clone());
            }
        }
        let old = self.id(api)?;
        // (saved again without a word about its conversation, Gmail would move it to a new one)
        let own = self.get().map(|d| d.thread).filter(|t| old.is_some() && !t.is_empty());
        let d = api.save_draft(old.as_deref(), &raw(), thread.or(own.as_deref()), progress)?;
        let mut at = lock(&self.0.at);
        at.was.push(d.msg.clone());
        (at.draft, at.holds, at.saved) = (Some(d.clone()), Some(print), ticket);
        Ok(Some(d))
    }

    /// The demo's draft: it's nowhere.
    pub fn pretend(&self, print: u64, key: &str) {
        let mut at = lock(&self.0.at);
        let d = DraftRef { id: format!("draft-{key}"), msg: format!("draft-{key}"), ..Default::default() };
        at.was.push(d.msg.clone());
        (at.draft, at.holds) = (Some(d), Some(print));
    }

    /// From here on nothing is saved any more; [`Slot::delete`] does the rest.
    pub fn discard(&self) {
        lock(&self.0.at).dropped = true;
    }

    /// Deletes the draft, also one that's still being saved.
    pub fn delete(&self, api: &Api) -> Result<(), String> {
        self.discard();
        let _turn = lock(&self.0.turn);
        if let Some(id) = self.id(api)? {
            match api.delete_draft(&id) {
                Err(e) if !is_gone(&e) => return Err(e),
                _ => {}
            }
        }
        lock(&self.0.at).draft = None;
        Ok(())
    }

    /// The draft isn't there any more: the next save makes a new one.
    fn lost(&self) {
        let mut at = lock(&self.0.at);
        (at.draft, at.holds) = (None, None);
    }

    /// What another process knows about it.
    fn learn(&self, other: &Slot) {
        if let Some(d) = other.get() {
            let mut at = lock(&self.0.at);
            at.was.push(d.msg.clone());
            at.draft = Some(d);
        }
    }
}

// ------------------------------------------------------------------ on its way

/// How far a message is after "Send".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Out {
    /// when "Send" was clicked (unix ms, like the others)
    pub since: i64,
    /// how long "Undo" is offered (ms)
    pub undo: i64,
    /// Gmail has it as a draft, and this is when it goes (0: not there yet)
    pub due: i64,
    /// Gmail was asked to send it; what came of it isn't known yet
    pub asked: bool,
    pub tries: u32,
    /// why it didn't go yet, and when it's tried again
    pub error: String,
    pub retry_at: i64,
}

impl Out {
    pub fn now(undo_secs: u32) -> Out {
        Out { since: now_ms(), undo: undo_secs as i64 * 1000, ..Default::default() }
    }
}

/// What the window hears about a message on its way.
#[derive(Clone)]
pub enum Step {
    /// how much of it is uploaded (0 to 1)
    Uploading(f32),
    /// Gmail has it; it goes when the time for "Undo" is over (at this time)
    Ready(DraftRef, i64),
    /// it didn't work yet: why, and when it's tried again
    Waiting(String, i64),
    Sent(SentRef),
    /// the notifier has sent it
    Elsewhere,
    /// Gmail won't take it: why, and the message
    Refused(String, Box<Compose>),
}

/// The window's hand on a message that's on its way.
#[derive(Default)]
pub struct Ctl {
    wish: Mutex<Wish>,
    changed: Condvar,
}

#[derive(Default)]
struct Wish {
    stop: bool,
    /// Gmail was asked: too late to stop it
    asked: bool,
    /// don't wait out the time for "Undo"
    hurry: bool,
    /// try again now
    again: bool,
}

impl Ctl {
    pub fn new(c: &Compose) -> Ctl {
        let asked = c.out.as_ref().is_some_and(|o| o.asked);
        Ctl { wish: Mutex::new(Wish { asked, ..Default::default() }), ..Default::default() }
    }

    /// Takes the message back: `c` is one to go on writing again, on disk too. False: too late,
    /// it's being sent.
    pub fn stop(&self, c: &mut Compose, store: &Store) -> bool {
        let mut w = lock(&self.wish);
        if w.asked {
            return false;
        }
        w.stop = true;
        c.out = None;
        // (before the thread that carries it lets go of it, see `carry`)
        store.save(c);
        self.changed.notify_all();
        true
    }

    /// Writes down how far the message is, unless it was taken back: from then on what's on disk
    /// is the window's business.
    fn note(&self, c: &Compose, store: &Store) -> Result<Saving, Fail> {
        let w = lock(&self.wish);
        if w.stop { Err(Fail::Stopped) } else { Ok(store.save(c)) }
    }

    /// The window closes: off with it.
    pub fn hurry(&self) {
        let mut w = lock(&self.wish);
        (w.hurry, w.again) = (true, true);
        self.changed.notify_all();
    }

    /// The connection (or the account) is back: no need to wait any longer.
    pub fn again(&self) {
        lock(&self.wish).again = true;
        self.changed.notify_all();
    }

    pub fn too_late(&self) -> bool {
        lock(&self.wish).asked
    }

    /// Waits until `until` (unix ms), for "Undo" or for another try. False: it was taken back.
    fn wait(&self, until: i64, undo: bool) -> bool {
        // (not by the clock from here on, in case that's changed)
        let end = Instant::now() + Duration::from_millis((until - now_ms()).clamp(0, 3_600_000) as u64);
        let mut w = lock(&self.wish);
        loop {
            if w.stop {
                return false;
            }
            let now = Instant::now();
            if now >= end || undo && w.hurry || !undo && std::mem::take(&mut w.again) {
                return true;
            }
            w = self.changed.wait_timeout(w, end - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// The point of no return. False: it was taken back just before.
    fn ask(&self) -> bool {
        let mut w = lock(&self.wish);
        w.asked = !w.stop;
        w.asked
    }

    /// It didn't go after all.
    fn unask(&self) {
        lock(&self.wish).asked = false;
    }
}

enum Fail {
    /// taken back
    Stopped,
    Later(String),
    Never(String),
}

fn sort(e: String) -> Fail {
    if is_temporary(&e) || signed_out(&e) { Fail::Later(e) } else { Fail::Never(e) }
}

enum Went {
    Out(SentRef),
    /// still in Drafts
    Not,
    /// neither in Drafts nor sent: somebody deleted it
    Nowhere,
}

/// (tests don't have all day)
const fn ms(n: u64) -> u64 {
    if cfg!(test) { n / 20 } else { n }
}

/// What became of a draft Gmail was asked to send when the answer got lost.
fn went_out(api: &Api, d: &DraftRef) -> Result<Went, String> {
    if api.has_draft(&d.id)? {
        return Ok(Went::Not);
    }
    // It isn't a draft any more, so it was sent, or else deleted by hand somewhere. It gets a
    // while to turn up among the sent ones: sending it again too early would be worse.
    for pause in [0, 1500, 2000, 3000, 5000, 8000] {
        std::thread::sleep(Duration::from_millis(ms(pause)));
        // (a minute's grace: the times are Gmail's own, but not all from one of its computers)
        if let Some(msg) = api.sent_in(&d.thread, d.at - 60_000)? {
            return Ok(Went::Out(SentRef { msg, thread: d.thread.clone() }));
        }
    }
    Ok(Went::Nowhere)
}

/// One try at getting a message out. `account`: its account, if it's signed in.
fn attempt(c: &mut Compose, store: &Store, ctl: &Ctl, account: &dyn Fn() -> Option<Api>, tell: &dyn Fn(Step)) -> Result<SentRef, Fail> {
    let account = || account().ok_or(Fail::Later(crate::auth::REAUTH.into()));
    let api = account()?;
    let log = Log(c.key.clone());
    let mut out = c.out.clone().unwrap_or_default();
    if out.asked {
        // asked before, and then the connection broke, or the PC went off
        ctl.ask();
        match went_out(&api, &c.draft.get().unwrap_or_default()).map_err(sort)? {
            Went::Out(s) => {
                log.line("had been sent already");
                return Ok(s);
            }
            Went::Not => log.line("hadn't been sent: again"),
            Went::Nowhere => c.draft.lost(),
        }
        out.asked = false;
        c.out = Some(out.clone());
        ctl.note(c, store)?;
        ctl.unask();
    }
    for _ in 0..2 {
        if c.waiting() {
            c.finish_files(&api).map_err(sort)?;
            ctl.note(c, store)?;
        }
        let print = c.print();
        let begun = Instant::now();
        let new = !c.draft.holds(print);
        let progress = |f: f32| tell(Step::Uploading(f));
        let saved = c.draft.save(&api, c.draft.ticket(), print, || crate::mime::build(&c.outgoing()), c.thread.as_deref(), &progress);
        let d = saved.map_err(sort)?.ok_or(Fail::Stopped)?;
        if new {
            log.line(&format!("{} KB of files uploaded in {:.1} s", c.size() / 1024, begun.elapsed().as_secs_f32()));
        }
        if out.due == 0 {
            out.due = now_ms() + out.undo;
        }
        (out.error, out.retry_at) = Default::default();
        c.out = Some(out.clone());
        ctl.note(c, store)?;
        tell(Step::Ready(d.clone(), out.due));
        if !ctl.wait(out.due, true) {
            return Err(Fail::Stopped);
        }
        // (signed out meanwhile, or signed in again)
        let api = account()?;
        // written down before it's asked for: whatever happens then, it won't go twice
        out.asked = true;
        c.out = Some(out.clone());
        if let Err(e) = ctl.note(c, store)?.done() {
            log.line(&format!("couldn't be written down: {e}"));
        }
        if !ctl.ask() {
            return Err(Fail::Stopped);
        }
        let begun = Instant::now();
        let e = match api.send_draft(&d.id) {
            Ok(s) => {
                log.line(&format!("sent in {:.1} s, {:.1} s after the click", begun.elapsed().as_secs_f32(), (now_ms() - out.since) as f32 / 1000.0));
                return Ok(s);
            }
            Err(e) => e,
        };
        log.line(&format!("sending failed: {e}"));
        if is_temporary(&e) || is_gone(&e) {
            // it may have gone out all the same
            if is_temporary(&e) {
                std::thread::sleep(Duration::from_millis(ms(1500)));
            }
            match went_out(&api, &d).map_err(sort)? {
                Went::Out(s) => {
                    log.line("but it did go out");
                    return Ok(s);
                }
                Went::Not => {}
                Went::Nowhere => {
                    log.line("its draft is gone: saved again");
                    c.draft.lost();
                    out.asked = false;
                    c.out = Some(out.clone());
                    ctl.note(c, store)?;
                    ctl.unask();
                    continue;
                }
            }
        }
        out.asked = false;
        c.out = Some(out);
        ctl.note(c, store)?;
        ctl.unask();
        return Err(if is_gone(&e) { Fail::Later(e) } else { sort(e) });
    }
    Err(Fail::Never("Gmail doesn't keep the draft".into()))
}

/// How long to wait after so many tries, in ms.
fn pause(tries: u32, e: &str) -> i64 {
    // (Gmail says when, but may take it earlier)
    if let Some(t) = crate::api::again_in(e) {
        return (t.as_millis() as i64).clamp(5_000, 3_600_000);
    }
    if signed_out(e) {
        return 300_000; // (signing in ends the wait at once)
    }
    // asking whether the connection is back costs nothing
    let most = if crate::api::is_network(e) { 15_000 } else { 60_000 };
    ms((2_000 << tries.min(5)).min(most)) as i64
}

/// Notes that a try failed, and when the next one is.
fn put_off(c: &mut Compose, e: String) -> i64 {
    let out = c.out.get_or_insert_default();
    out.tries += 1;
    out.retry_at = now_ms() + pause(out.tries, &e);
    out.error = e;
    out.retry_at
}

/// Takes a message all the way (on a thread of its own). `fresh`: it was sent just now, and isn't
/// on disk yet; else it's from last time, and the notifier may be at it.
pub fn carry(mut c: Compose, fresh: bool, store: &Store, ctl: &Ctl, api: &dyn Fn() -> Option<Api>, tell: &dyn Fn(Step)) {
    let log = Log(c.key.clone());
    // (first of all, so that the notifier can't take it out of the window's hands)
    let _claim = loop {
        if let Some(x) = store.claim(&c.key) {
            break x;
        }
        if !ctl.wait(now_ms() + 300, false) {
            return;
        }
    };
    if fresh {
        log.line(&format!("send: {} people, {} files, {} KB", c.everyone().len(), c.files.len(), c.size() / 1024));
        match ctl.note(&c, store).map(Saving::done) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log.line(&format!("couldn't be written down: {e}")),
            Err(_) => return taken_back(&log, store),
        }
    } else {
        // (it may be there, but unreadable for a while: that doesn't mean it was sent)
        let mut kept = store.read(&c.key);
        for _ in 0..10 {
            if kept.is_some() || !store.has(&c.key) {
                break;
            }
            if !ctl.wait(now_ms() + 1000, false) {
                return;
            }
            kept = store.read(&c.key);
        }
        match kept {
            Some(x) if x.out.is_some() => {
                c.out = x.out;
                c.draft.learn(&x.draft);
            }
            Some(_) => {}
            None if store.has(&c.key) => log.line("its copy can't be read; going on without"),
            None => return tell(Step::Elsewhere),
        }
    }
    loop {
        match attempt(&mut c, store, ctl, api, tell) {
            Ok(s) => {
                store.remove(&c.key);
                store.flush();
                return tell(Step::Sent(s));
            }
            Err(Fail::Stopped) => return taken_back(&log, store),
            Err(Fail::Never(e)) => {
                log.line(&format!("refused: {e}"));
                c.out = None;
                // (on disk before the claim ends: nobody else is to try it)
                match ctl.note(&c, store) {
                    Ok(s) => drop(s.done()),
                    Err(_) => return taken_back(&log, store),
                }
                return tell(Step::Refused(e, Box::new(c)));
            }
            Err(Fail::Later(e)) => {
                log.line(&format!("put off: {e}"));
                let at = put_off(&mut c, e.clone());
                let _ = ctl.note(&c, store);
                tell(Step::Waiting(e, at));
                if !ctl.wait(at, false) {
                    return taken_back(&log, store);
                }
            }
        }
    }
}

/// How the demo sends: nothing leaves the PC. `GM_DEMO_SEND=offline` or `=refuse` shows what
/// trouble looks like.
pub fn pretend(mut c: Compose, ctl: &Ctl, tell: &dyn Fn(Step)) {
    let how = std::env::var("GM_DEMO_SEND").unwrap_or_default();
    for k in 1..=5 {
        tell(Step::Uploading(k as f32 / 5.0));
        if !ctl.wait(now_ms() + 60 + c.size() as i64 / 20_000, false) {
            return;
        }
    }
    if how == "refuse" {
        c.out = None;
        return tell(Step::Refused("400 Invalid To header".into(), Box::new(c)));
    }
    if how == "offline" {
        let at = now_ms() + 15_000;
        tell(Step::Waiting("Network error: io: No such host is known.".into(), at));
        if !ctl.wait(at, false) {
            return;
        }
    }
    let thread = c.thread.clone().unwrap_or_else(|| format!("demo-{}", c.key));
    let due = now_ms() + c.out.as_ref().map_or(0, |o| o.undo);
    tell(Step::Ready(DraftRef { id: format!("draft-{}", c.key), msg: format!("draft-{}", c.key), thread: thread.clone(), at: now_ms() }, due));
    if ctl.wait(due, true) && ctl.ask() {
        tell(Step::Sent(SentRef { msg: format!("sent-{}", c.key), thread }));
    }
}

/// Undone: the copy on disk says so (see [`Ctl::stop`]) before anyone else can claim it.
fn taken_back(log: &Log, store: &Store) {
    log.line("taken back");
    store.flush();
}

/// Which accounts have messages waiting to go.
pub fn waiting(store: &Store) -> Vec<String> {
    store.keys().iter().filter_map(|k| store.peek(k)).filter(|c| c.out.is_some()).map(|c| c.from.email).collect()
}

/// What the notifier did with a message the window left behind.
pub enum Left {
    Sent { thread: String, subject: String, to: String },
    /// it's opened again with the window
    Refused { subject: String, error: String },
}

/// The notifier's look at messages the window couldn't finish before it was closed. One try for
/// each that's due; `online`: also those that wait for the connection.
pub fn visit(store: &Store, acct: &str, api: &Api, online: bool) -> Vec<Left> {
    let mut done = vec![];
    for key in store.keys() {
        let due = |c: &Compose| c.from.email == acct && c.out.as_ref().is_some_and(|o| o.retry_at <= now_ms() || online && crate::api::is_network(&o.error));
        if !store.peek(&key).is_some_and(|c| due(&c)) {
            continue;
        }
        // (the window has it)
        let Some(_claim) = store.claim(&key) else { continue };
        let Some(mut c) = store.read(&key).filter(|c| c.out.is_some()) else { continue };
        let log = Log(key.clone());
        log.line("the notifier takes over");
        match attempt(&mut c, store, &Ctl::default(), &|| Some(api.clone()), &|_| {}) {
            Ok(s) => {
                store.remove(&key);
                store.flush();
                done.push(Left::Sent { thread: s.thread, subject: c.subject.clone(), to: c.to_names() });
            }
            Err(Fail::Stopped) => {}
            Err(Fail::Never(e)) => {
                log.line(&format!("refused: {e}"));
                c.out = None;
                c.saved_note = format!("Not sent: {e}");
                store.save(&c);
                store.flush();
                done.push(Left::Refused { subject: c.subject.clone(), error: e });
            }
            Err(Fail::Later(e)) => {
                log.line(&format!("put off: {e}"));
                put_off(&mut c, e);
                store.save(&c);
                store.flush();
            }
        }
    }
    done
}

/// Sends a scheduled draft. None: it's gone from Drafts and wasn't sent either (deleted).
/// `asked`: Gmail was asked before, and nobody knows what came of it.
pub fn send_scheduled(api: &Api, d: &DraftRef, asked: bool) -> Result<Option<SentRef>, String> {
    let find = || went_out(api, d).map(|w| match w {
        Went::Out(s) => Some(Some(s)),
        Went::Nowhere => Some(None),
        Went::Not => None,
    });
    if asked {
        if let Some(r) = find()? {
            return Ok(r);
        }
    }
    // thrown away on another device (Gmail would send it out of the trash all the same)
    if api.draft_labels(&d.id)?.is_some_and(|l| l.iter().any(|x| x == crate::model::TRASH)) {
        return Ok(None);
    }
    match api.send_draft(&d.id) {
        Ok(s) => Ok(Some(s)),
        Err(e) if is_temporary(&e) || is_gone(&e) => {
            std::thread::sleep(Duration::from_millis(ms(1500)));
            find()?.ok_or(e)
        }
        Err(e) => Err(e),
    }
}

// ------------------------------------------------------------------ the log

/// `send.log` in the settings folder: when each message went and what got in the way. No
/// addresses, subjects or text.
pub struct Log(String);

impl Log {
    pub fn line(&self, what: &str) {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = lock(&ONE);
        let path = crate::config::data_dir().join("send.log");
        // (only the newest part is worth anything)
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
            let _ = std::fs::rename(&path, path.with_extension("old.log"));
        }
        use std::io::Write;
        let role = if std::env::args().any(|a| a == "--background") { "notifier" } else { "window" };
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{} {role} {} {what}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), &self.0[..self.0.len().min(6)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::Kind;
    use crate::fake::{Fake, Trouble};
    use crate::keep::tests::scratch;
    use crate::mime::Part;
    use crate::model::Address;

    fn mail(undo_secs: u32) -> Compose {
        let mut c = Compose::new(1, &crate::compose::tests::me(), "");
        c.to = vec![Address { name: "כהן, רון".into(), email: "ron@x.com".into() }].into();
        c.subject = "Plan".into();
        c.body = "שלום רון,\nsee you".into();
        c.out = Some(Out::now(undo_secs));
        c
    }

    /// Sends it to the end; what the window heard on the way, without the percentages.
    fn send(fake: &Fake, store: &Store, c: Compose, fresh: bool) -> Vec<Step> {
        let heard = Mutex::new(vec![]);
        let api = fake.api();
        let ctl = Ctl::new(&c);
        carry(c, fresh, store, &ctl, &|| Some(api.clone()), &|s| {
            if !matches!(s, Step::Uploading(_)) {
                lock(&heard).push(s);
            }
        });
        heard.into_inner().unwrap()
    }

    /// The one mail that was sent, and nothing left anywhere.
    fn only_one(fake: &Fake, store: &Store) -> crate::model::Message {
        let s = fake.now();
        assert_eq!((s.sent().len(), s.drafts.len()), (1, 0), "{:#?}", s.log);
        assert!(store.files().is_empty(), "{:?}", store.files());
        s.sent()[0].read()
    }

    #[test]
    fn goes_out_once() {
        let (fake, store) = (Fake::start(), scratch("send"));
        let mut c = mail(0);
        c.bcc = vec![Address { name: String::new(), email: "hidden@x.com".into() }].into();
        c.files.push(Part::new("תוכנית.pdf", "application/pdf", vec![7; 300_000]));
        let steps = send(&fake, &store, c, true);
        assert!(matches!(&steps[..], [Step::Ready(..), Step::Sent(_)]));
        let m = only_one(&fake, &store);
        assert_eq!((m.subject.as_str(), m.to[0].email.as_str(), m.to[0].name.as_str()), ("Plan", "ron@x.com", "כהן, רון"));
        assert_eq!(m.bcc[0].email, "hidden@x.com");
        assert_eq!((m.attachments[0].filename.as_str(), m.attachments[0].size), ("תוכנית.pdf", 300_000));
        assert!(m.html.unwrap().contains("שלום רון,"));
        store.delete();
    }

    #[test]
    fn trouble_on_the_way() {
        // whatever breaks, wherever: it goes out, once
        let all = [Trouble::Refuse, Trouble::NoAnswer, Trouble::Break(270_000), Trouble::Status(500, "Backend Error"), Trouble::Status(503, "Try again")];
        let at = ["POST /upload", "PUT /session", "drafts/send"];
        std::thread::scope(|s| {
            for t in &all {
                for on in at {
                    if matches!(t, Trouble::Break(_)) && on != "PUT /session" {
                        continue;
                    }
                    s.spawn(move || {
                        let (fake, store) = (Fake::start(), scratch("trouble"));
                        fake.trouble(on, &[t.clone()]);
                        let mut c = mail(0);
                        c.files.push(Part::new("a.bin", "application/octet-stream", vec![1; 600_000]));
                        let steps = send(&fake, &store, c, true);
                        assert!(matches!(steps.last(), Some(Step::Sent(_))), "{t:?} at {on}");
                        assert_eq!(only_one(&fake, &store).attachments[0].size, 600_000, "{t:?} at {on}");
                        assert!(fake.now().trouble.is_empty());
                        store.delete();
                    });
                }
            }
        });
    }

    #[test]
    fn waits_for_the_connection() {
        let (fake, store) = (Fake::start(), scratch("offline"));
        fake.now().offline = true;
        let c = mail(0);
        let (ctl, api) = (Ctl::new(&c), fake.api());
        let heard = Mutex::new(vec![]);
        std::thread::scope(|s| {
            s.spawn(|| carry(c, true, &store, &ctl, &|| Some(api.clone()), &|s| lock(&heard).push(s)));
            while !lock(&heard).iter().any(|s| matches!(s, Step::Waiting(e, _) if crate::api::is_network(e))) {
                std::thread::sleep(Duration::from_millis(20));
            }
            // it's safe on this PC meanwhile
            store.flush();
            let kept = store.all().remove(0);
            assert!(kept.out.is_some_and(|o| o.tries > 0 && !o.asked));
            fake.now().offline = false;
            ctl.again();
        });
        assert!(matches!(lock(&heard).last(), Some(Step::Sent(_))));
        only_one(&fake, &store);
        store.delete();
    }

    #[test]
    fn waits_for_signing_in() {
        let (fake, store) = (Fake::start(), scratch("signin"));
        let c = mail(0);
        let (ctl, api) = (Ctl::new(&c), Mutex::new(None));
        let heard = Mutex::new(vec![]);
        std::thread::scope(|s| {
            s.spawn(|| carry(c, true, &store, &ctl, &|| lock(&api).clone(), &|s| lock(&heard).push(s)));
            while !matches!(lock(&heard).last(), Some(Step::Waiting(e, _)) if signed_out(e)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            *lock(&api) = Some(fake.api());
            ctl.again();
        });
        only_one(&fake, &store);
        store.delete();
    }

    #[test]
    fn taking_it_back() {
        let (fake, store) = (Fake::start(), scratch("undo"));
        let c = mail(30);
        let mut mine = c.clone();
        let (ctl, api) = (Ctl::new(&c), fake.api());
        let heard = Mutex::new(vec![]);
        std::thread::scope(|s| {
            s.spawn(|| carry(c, true, &store, &ctl, &|| Some(api.clone()), &|s| lock(&heard).push(s)));
            while !matches!(lock(&heard).last(), Some(Step::Ready(..))) {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(!ctl.too_late() && ctl.stop(&mut mine, &store));
        });
        // a draft again, in Gmail and here
        assert!(fake.now().sent().is_empty() && fake.now().drafts.len() == 1);
        let kept = store.all().remove(0);
        assert!(kept.out.is_none() && kept.draft.exists() && mine.out.is_none());
        assert!(waiting(&store).is_empty());
        // sent again after a change: the same draft, with the new text
        mine.body = "second thoughts".into();
        mine.out = Some(Out::now(0));
        send(&fake, &store, mine, true);
        assert!(only_one(&fake, &store).text.unwrap().contains("second thoughts"));
        store.delete();
    }

    #[test]
    fn taking_it_back_while_offline() {
        let (fake, store) = (Fake::start(), scratch("undo2"));
        fake.now().offline = true;
        let c = mail(5);
        let mut mine = c.clone();
        let (ctl, api) = (Ctl::new(&c), fake.api());
        std::thread::scope(|s| {
            s.spawn(|| carry(c, true, &store, &ctl, &|| Some(api.clone()), &|_| {}));
            std::thread::sleep(Duration::from_millis(300));
            assert!(ctl.stop(&mut mine, &store));
        });
        assert!(store.all().remove(0).out.is_none());
        fake.now().offline = false;
        assert!(visit(&store, &mine.from.email, &fake.api(), true).is_empty());
        assert!(fake.now().sent().is_empty());
        store.delete();
    }

    #[test]
    fn once_it_is_asked_for_it_is_too_late() {
        let (fake, store) = (Fake::start(), scratch("late"));
        let c = mail(0);
        let mut mine = c.clone();
        let (ctl, api) = (Ctl::new(&c), fake.api());
        carry(c, true, &store, &ctl, &|| Some(api.clone()), &|_| {});
        assert!(ctl.too_late() && !ctl.stop(&mut mine, &store));
        assert!(mine.out.is_some());
        only_one(&fake, &store);
        store.delete();
    }

    /// Something has its copy open when it's this one's turn: that doesn't mean it was sent.
    #[test]
    fn unreadable_for_a_while() {
        let (fake, store) = (Fake::start(), scratch("unreadable"));
        let mut c = mail(0);
        c.files.push(Part::new("a.bin", "application/octet-stream", vec![1; 5000]));
        store.save(&c).done().unwrap();
        let left = store.all().remove(0);
        let t = crate::disk::tests::scanner(&store.path(&c.key), 4000);
        let steps = send(&fake, &store, left, false);
        t.join().unwrap();
        assert!(matches!(&steps[..], [Step::Ready(..), Step::Sent(_)]), "{}", steps.len());
        assert_eq!(only_one(&fake, &store).attachments[0].size, 5000);
        store.delete();
    }

    /// The app (or the PC) went down at some point on the way. Next time it goes on from there.
    #[test]
    fn after_a_crash() {
        // before anything reached Gmail
        let (fake, store) = (Fake::start(), scratch("crash1"));
        let c = mail(0);
        store.save(&c).done().unwrap();
        assert_eq!(waiting(&store), ["dana.levi@gmail.com"]);
        send(&fake, &store, store.all().remove(0), false);
        only_one(&fake, &store);

        // as a draft, not asked to go yet
        let (fake, store) = (Fake::start(), scratch("crash2"));
        let mut c = mail(0);
        c.draft.save(&fake.api(), 1, c.print(), || crate::mime::build(&c.outgoing()), None, &|_| {}).unwrap();
        c.out.as_mut().unwrap().due = now_ms();
        store.save(&c).done().unwrap();
        send(&fake, &store, store.all().remove(0), false);
        only_one(&fake, &store);

        // asked to go, and it went
        let (fake, store) = (Fake::start(), scratch("crash3"));
        let mut c = mail(0);
        let d = c.draft.save(&fake.api(), 1, c.print(), || crate::mime::build(&c.outgoing()), None, &|_| {}).unwrap().unwrap();
        c.out.as_mut().unwrap().asked = true;
        store.save(&c).done().unwrap();
        fake.api().send_draft(&d.id).unwrap();
        let steps = send(&fake, &store, store.all().remove(0), false);
        assert!(matches!(&steps[..], [Step::Sent(s)] if s.thread == d.thread));
        only_one(&fake, &store);

        // asked to go, but that never arrived
        let (fake, store) = (Fake::start(), scratch("crash4"));
        let mut c = mail(0);
        c.draft.save(&fake.api(), 1, c.print(), || crate::mime::build(&c.outgoing()), None, &|_| {}).unwrap();
        c.out.as_mut().unwrap().asked = true;
        store.save(&c).done().unwrap();
        send(&fake, &store, store.all().remove(0), false);
        only_one(&fake, &store);
        store.delete();

        // asked to go, never arrived, and someone deleted the draft: it's written down again
        let (fake, store) = (Fake::start(), scratch("crash5"));
        let mut c = mail(0);
        let d = c.draft.save(&fake.api(), 1, c.print(), || crate::mime::build(&c.outgoing()), None, &|_| {}).unwrap().unwrap();
        c.out.as_mut().unwrap().asked = true;
        store.save(&c).done().unwrap();
        fake.api().delete_draft(&d.id).unwrap();
        send(&fake, &store, store.all().remove(0), false);
        only_one(&fake, &store);
        store.delete();
    }

    #[test]
    fn gmail_says_no() {
        let (fake, store) = (Fake::start(), scratch("no"));
        fake.trouble("drafts/send", &[Trouble::Status(400, "Invalid To header")]);
        let steps = send(&fake, &store, mail(0), true);
        let Some(Step::Refused(e, c)) = steps.last() else { panic!() };
        assert!(e.contains("Invalid To header") && c.out.is_none() && c.body.contains("see you"));
        // nothing's lost: it's still here and in Drafts, and doesn't go by itself
        assert!(store.all().remove(0).out.is_none() && fake.now().drafts.len() == 1 && waiting(&store).is_empty());
        let mut c = (**c).clone();
        c.out = Some(Out::now(0));
        send(&fake, &store, c, true);
        only_one(&fake, &store);
        store.delete();
    }

    #[test]
    fn a_draft_being_saved_meanwhile() {
        let (fake, store) = (Fake::start(), scratch("autosave"));
        let mut c = mail(0);
        c.files.push(Part::new("a.bin", "application/octet-stream", vec![1; 900_000]));
        // the autosave is on its way with an older text
        let old = c.clone();
        let ticket = old.draft.ticket();
        c.body = "the last word".into();
        let api = fake.api();
        std::thread::scope(|s| {
            s.spawn(|| old.draft.save(&api, ticket, old.print(), || crate::mime::build(&old.outgoing()), None, &|_| {}));
            std::thread::sleep(Duration::from_millis(5));
            send(&fake, &store, c, true);
        });
        assert!(only_one(&fake, &store).text.unwrap().contains("the last word"));
        store.delete();
    }

    #[test]
    fn a_late_autosave_changes_nothing() {
        let fake = Fake::start();
        let c = mail(0);
        let (old, new) = (c.draft.ticket(), c.draft.ticket());
        c.draft.save(&fake.api(), new, 2, || b"Subject: new\r\n\r\n".to_vec(), None, &|_| {}).unwrap();
        c.draft.save(&fake.api(), old, 1, || b"Subject: old\r\n\r\n".to_vec(), None, &|_| {}).unwrap();
        assert!(fake.now().drafts.values().all(|m| m.raw.starts_with(b"Subject: new")));
        assert!(c.draft.holds(2));
        // discarded while a save is on its way: it's gone, and stays gone
        let ticket = c.draft.ticket();
        c.draft.delete(&fake.api()).unwrap();
        assert_eq!(c.draft.save(&fake.api(), ticket, 3, Vec::new, None, &|_| {}), Ok(None));
        assert!(fake.now().drafts.is_empty());
    }

    #[test]
    fn window_and_notifier_at_once() {
        let (fake, store) = (Fake::start(), scratch("both"));
        let c = mail(0);
        store.save(&c).done().unwrap();
        let email = c.from.email.clone();
        std::thread::scope(|s| {
            s.spawn(|| send(&fake, &store, store.all().remove(0), false));
            for _ in 0..3 {
                s.spawn(|| visit(&store, &email, &fake.api(), true));
            }
        });
        only_one(&fake, &store);
        store.delete();
    }

    #[test]
    fn the_notifier_finishes_what_was_left() {
        let (fake, store) = (Fake::start(), scratch("left"));
        let mut c = mail(0);
        c.out.as_mut().unwrap().error = "Network error: x".into();
        c.out.as_mut().unwrap().retry_at = now_ms() + 60_000;
        store.save(&c).done().unwrap();
        // not its account, and not its time
        assert!(visit(&store, "other@x.com", &fake.api(), true).is_empty() && visit(&store, &c.from.email, &fake.api(), false).is_empty());
        let done = visit(&store, &c.from.email, &fake.api(), true);
        assert!(matches!(&done[..], [Left::Sent { subject, to, .. }] if subject == "Plan" && to == "כהן, רון"), "{}", fake.now().sent().len());
        only_one(&fake, &store);

        // refused: it's an open draft again, and says why
        let c = mail(0);
        store.save(&c).done().unwrap();
        fake.trouble("drafts/send", &[Trouble::Status(400, "Invalid To header")]);
        assert!(matches!(&visit(&store, &c.from.email, &fake.api(), true)[..], [Left::Refused { .. }]));
        let kept = store.all().remove(0);
        assert!(kept.out.is_none() && kept.saved_note.contains("Invalid To header"));
        store.delete();
    }

    #[test]
    fn a_reply_stays_in_its_conversation() {
        let (fake, store) = (Fake::start(), scratch("reply"));
        let m = fake.now().deliver("From: Ron <ron@x.com>\r\nTo: dana.levi@gmail.com\r\nSubject: Plan\r\nMessage-ID: <a@x>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nWhat do you think?", None);
        let mut c = Compose::reply(1, &crate::compose::tests::me(), &m.read(), Kind::Reply, "");
        c.body = "Good".into();
        c.out = Some(Out::now(0));
        send(&fake, &store, c, true);
        let sent = only_one(&fake, &store);
        assert_eq!((sent.thread_id, sent.in_reply_to, sent.references), (m.thread, "<a@x>".to_string(), "<a@x>".to_string()));
        store.delete();
    }

    #[test]
    fn clocks_that_do_not_agree() {
        // this PC's clock is two hours ahead of Gmail's, and the answer to "send" gets lost
        let (fake, store) = (Fake::start(), scratch("clock"));
        fake.now().ahead = -7_200_000;
        fake.trouble("drafts/send", &[Trouble::NoAnswer]);
        send(&fake, &store, mail(0), true);
        only_one(&fake, &store);
        store.delete();
    }

    #[test]
    fn saved_again_it_stays_where_it_is() {
        let fake = Fake::start();
        let (api, mut c) = (fake.api(), mail(0));
        let save = |c: &Compose| c.draft.save(&api, c.draft.ticket(), c.print(), || crate::mime::build(&c.as_draft()), c.thread.as_deref(), &|_| {}).unwrap().unwrap();
        let first = save(&c);
        c.body += "!";
        let second = save(&c);
        assert_eq!((&second.id, &second.thread), (&first.id, &first.thread));
        assert_ne!(second.msg, first.msg);
        // also after the window was closed and opened again
        let mut c: Compose = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        c.subject = "Another plan".into();
        assert_eq!(save(&c).thread, first.thread);
        // deleted somewhere else meanwhile, together with its conversation: a new one
        api.delete_draft(&first.id).unwrap();
        c.body += "!";
        let new = save(&c);
        assert_ne!(new.id, first.id);
        assert_eq!(fake.now().drafts.len(), 1);
    }

    #[test]
    fn scheduled_mail_goes_once_too() {
        let fake = Fake::start();
        let api = fake.api();
        let draft = || api.save_draft(None, b"To: ron@x.com\r\nSubject: x\r\n\r\nhi", None, &|_| {}).unwrap();
        let d = draft();
        fake.trouble("drafts/send", &[Trouble::NoAnswer]);
        assert!(send_scheduled(&api, &d, false).unwrap().is_some());
        // asked again, not knowing what became of it
        assert!(send_scheduled(&api, &d, true).unwrap().is_some());
        assert_eq!(fake.now().sent().len(), 1);
        // deleted by hand before its time
        let d = draft();
        api.delete_draft(&d.id).unwrap();
        assert_eq!(send_scheduled(&api, &d, false), Ok(None));
        // offline: later
        let d = draft();
        fake.now().offline = true;
        assert!(send_scheduled(&api, &d, false).is_err_and(|e| is_temporary(&e)));
        fake.now().offline = false;
        assert!(send_scheduled(&api, &d, true).unwrap().is_some());
        let s = fake.now();
        assert_eq!((s.sent().len(), s.drafts.len()), (2, 0));
    }

    #[test]
    fn how_long_it_waits() {
        assert!(pause(1, "500 x") < pause(3, "500 x"));
        assert_eq!(pause(9, "Network error: x"), ms(15_000) as i64);
        assert_eq!(pause(1, crate::auth::REAUTH), 300_000);
        let at = chrono::Utc::now() + chrono::Duration::minutes(10);
        let p = pause(1, &format!("429 User-rate limit exceeded.  Retry after {}", at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)));
        assert!((590_000..=600_000).contains(&p), "{p}");
    }
}
