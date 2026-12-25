//! The Gmail REST API for one account. Cheap to clone (the token is shared), so every request
//! can run on its own thread.

use crate::auth;
use crate::clips::{Clip, Found};
use crate::config::ClientCreds;
use crate::model::{Address, Attachment, Change, Label, Message, Thread, ThreadSummary, What, follow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const HOST: &str = "https://gmail.googleapis.com";
/// In place of an attachment's id: the whole message, as a file.
pub const WHOLE: &str = "raw";
const CALENDAR: &str = "https://www.googleapis.com";
const META_HEADERS: &str = "metadataHeaders=From&metadataHeaders=To&metadataHeaders=Subject&metadataHeaders=Content-Type";

/// Error text when the Gmail API isn't switched on in the user's Google Cloud project.
pub const API_OFF: &str = "The Gmail API isn't enabled for your Google Cloud project yet.";

/// Gmail lets an app use 6,000 "units" a minute in each account (since May 2026; every request
/// has its price, see [`cost`]). When they're used up it refuses everything for most of a minute,
/// sending too. (Measured: it's the last 60 seconds that count, not the minute of the clock.)
/// So the app keeps count itself, and what can wait leaves room for what can't: see [`Rank`].
const PER_MINUTE: f64 = 6_000.0;
const MINUTE: Duration = Duration::from_secs(60);

/// How much it matters that something goes through right now.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rank {
    /// nobody waits for it
    Later,
    /// what a list can do without for a moment
    Extra,
    /// the rows of a list, and what's done to many conversations at once
    Look,
    /// what was clicked on
    Click,
    /// saving and sending what was written
    Send,
}

impl Rank {
    /// How much of the minute's units may be gone after a request like this.
    fn limit(self) -> f64 {
        match self {
            Rank::Later => 2_000.0,
            Rank::Extra => 3_500.0,
            Rank::Look => 4_800.0,
            Rank::Click => 5_500.0,
            Rank::Send => 5_950.0,
        }
    }

    /// How long it waits for room before it's tried all the same: what counts is Gmail's own
    /// idea of how much is left. (As a part of the minute.)
    fn patience(self) -> f64 {
        match self {
            Rank::Later | Rank::Extra => 1000.0,
            Rank::Look => 1.05,
            Rank::Click => 0.08,
            Rank::Send => 0.04,
        }
    }
}

/// Whose turn it is to change something in the mailbox (see [`Api::turn`]).
#[derive(Default)]
struct Turns {
    next: AtomicU64,
    /// the turn it is now, and later ones that are over already
    now: Mutex<(u64, BTreeSet<u64>)>,
    over: Condvar,
}

struct Inner {
    client: ClientCreds,
    refresh: String,
    token: Mutex<Option<(String, Instant)>>,
    /// when Google said that the sign-in has ended
    over: Mutex<Option<Instant>>,
    /// what was used in the last minute: when, and how many units
    spent: Mutex<Vec<(Instant, f64)>>,
    minute: Duration,
    /// ... and since the start
    used: Mutex<f64>,
    /// when the list being loaded can go on, if it has to wait for the next units
    held: Mutex<Option<Instant>>,
    /// rows of conversations the way Gmail had them: they're only asked for again when a list or
    /// the history says that something changed (with a number that grows with use)
    known: Mutex<(u64, HashMap<String, (u64, ThreadSummary)>)>,
    /// the latest point of the mailbox's history that was heard of
    at: AtomicU64,
    turns: Turns,
    /// Gmail's server (tests have one of their own)
    host: String,
}

/// A draft in Gmail: its own id, and the message and conversation it shows up as.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftRef {
    pub id: String,
    pub msg: String,
    pub thread: String,
    /// when it was saved, by Gmail's clock (unix ms)
    pub at: i64,
}

/// A message that went out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentRef {
    pub msg: String,
    pub thread: String,
}

/// The price of a request in units
/// (https://developers.google.com/workspace/gmail/api/reference/quota).
pub fn cost(method: &str, path: &str) -> f64 {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let parts: Vec<&str> = p.split('/').collect();
    let whole = !(q.contains("format=metadata") || q.contains("format=minimal"));
    match (method, &parts[..]) {
        ("GET", ["threads"]) => 10.0,
        ("GET", ["threads", _]) => if whole { 120.0 } else { 40.0 },
        (_, ["threads", _, "modify" | "untrash"]) => 10.0,
        (_, ["threads", ..]) => 20.0,
        ("GET", ["messages"]) => 5.0,
        ("GET", ["messages", _]) => if whole { 60.0 } else { 20.0 },
        ("GET", ["messages", ..]) => 20.0,
        (_, ["messages", "batchModify" | "batchDelete"]) => 50.0,
        (_, ["messages" | "drafts", "send"]) => 100.0,
        (_, ["messages"]) => 25.0,
        (_, ["messages", _, "modify" | "untrash"]) => 5.0,
        (_, ["messages", _, "trash"]) => 20.0,
        (_, ["messages", ..]) => 10.0,
        ("GET", ["drafts"]) => 5.0,
        ("GET", ["drafts", _]) => if whole { 60.0 } else { 20.0 },
        ("PUT", ["drafts", _]) => 15.0,
        (_, ["drafts", ..]) => 10.0,
        ("GET", ["history"]) => 2.0,
        ("GET", _) => 1.0,
        _ => 5.0,
    }
}

/// How much a request matters, unless it's said otherwise ([`Api::later`]).
fn rank(method: &str, path: &str) -> Rank {
    let row = method == "GET" && path.contains("format=metadata&");
    if path.starts_with("drafts") || path.starts_with("history") || path.starts_with("profile") || path.contains("format=minimal") || path == "messages/send" {
        Rank::Send
    } else if row || method == "GET" && (path.starts_with("threads?") || path.starts_with("messages?") || path.starts_with("labels")) {
        Rank::Look
    } else {
        Rank::Click
    }
}

/// The file in an answer. One without it is a failed download, not an empty file.
fn bytes(v: &Value, field: &str) -> Result<Vec<u8>, String> {
    match v.get(field).and_then(|d| d.as_str()) {
        Some(d) => Ok(crate::mime::b64url_decode(d)),
        None if v.get("size").and_then(|n| n.as_u64()) == Some(0) => Ok(vec![]),
        None => Err("Gmail didn't send the file".into()),
    }
}

/// Hands out a message being uploaded, saying how far it is.
struct Watched<'a> {
    raw: &'a [u8],
    at: usize,
    progress: &'a dyn Fn(f32),
}

impl std::io::Read for Watched<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // (64 KB at a time, so that it's heard of often)
        let n = buf.len().min(self.raw.len() - self.at).min(64 * 1024);
        buf[..n].copy_from_slice(&self.raw[self.at..self.at + n]);
        self.at += n;
        (self.progress)(self.at as f32 / self.raw.len().max(1) as f32);
        Ok(n)
    }
}

/// "Quota exceeded" / "Rate limit exceeded": wait and try again.
fn rate_limited(status: u16, body: &str) -> bool {
    status == 429 || status == 403 && (body.contains("ateLimitExceeded") || body.contains("Quota exceeded") || body.contains("RATE_LIMIT_EXCEEDED"))
}

/// ... because the minute's units are used up (and not, say, for too many requests at once).
fn minute_used_up(body: &str) -> bool {
    body.contains("per minute") || body.contains("Query Cost")
}

/// The connection failed: Gmail wasn't reached, or its answer never arrived.
pub fn is_network(e: &str) -> bool {
    e.starts_with("Network error")
}

/// It'll probably work a bit later: no connection, or trouble at Gmail's end.
pub fn is_temporary(e: &str) -> bool {
    is_network(e) || e.starts_with('5') || e.starts_with("429") || e.contains("Quota") || e.contains("ate limit") || e.contains("ateLimitExceeded")
}

/// "User-rate limit exceeded.  Retry after 2026-12-24T15:05:01.000Z": how long that is from now.
pub fn again_in(e: &str) -> Option<Duration> {
    let t = e.split("Retry after ").nth(1)?.split(|c: char| c.is_whitespace() || c == '"').next()?;
    let t = chrono::DateTime::parse_from_rfc3339(t.trim_end_matches('.')).ok()?;
    Some(Duration::from_millis((t.timestamp_millis() - chrono::Utc::now().timestamp_millis()).max(0) as u64))
}

/// What was asked for isn't there (any more).
pub fn is_gone(e: &str) -> bool {
    e.starts_with("404") || e.contains("Requested entity was not found")
}

#[derive(Clone)]
pub struct Api {
    inner: Arc<Inner>,
    /// everything asked for through this one matters this much
    rank: Option<Rank>,
}

pub enum HistoryErr {
    /// the start point is too old; reload everything
    Expired,
    Other(String),
}

/// What happened in a mailbox between two points.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub start: u64,
    pub history_id: u64,
    /// (message id, labels) for every message added since
    pub added: Vec<(String, Vec<String>)>,
    /// what happened to each conversation, in order
    pub threads: HashMap<String, Vec<Change>>,
    /// labels that may have other counts now
    pub labels: BTreeSet<String>,
}

/// The error of a list nobody waits for any more.
pub const NOT_WANTED: &str = "Not wanted any more";

/// A place in the queue of changes to a mailbox. It's the next one's turn when it's dropped.
pub struct Turn {
    inner: Arc<Inner>,
    n: u64,
}

impl Turn {
    /// Until everything before it is done.
    pub fn wait(&self) {
        let mut now = self.inner.turns.now.lock().unwrap();
        while now.0 < self.n {
            now = self.inner.turns.over.wait(now).unwrap();
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut now = self.inner.turns.now.lock().unwrap_or_else(|e| e.into_inner());
        now.1.insert(self.n);
        while now.1.first() == Some(&now.0) {
            let n = now.0;
            now.1.remove(&n);
            now.0 += 1;
        }
        self.inner.turns.over.notify_all();
    }
}

impl Api {
    fn with(client: ClientCreds, refresh: String, host: &str, token: Option<(String, Instant)>, minute: Duration) -> Api {
        let inner = Inner {
            client,
            refresh,
            token: Mutex::new(token),
            over: Default::default(),
            spent: Default::default(),
            minute,
            used: Default::default(),
            held: Default::default(),
            known: Default::default(),
            at: Default::default(),
            turns: Default::default(),
            host: host.into(),
        };
        Api { inner: Arc::new(inner), rank: None }
    }

    pub fn new(client: ClientCreds, refresh: String) -> Api {
        let host = client.host.clone();
        Api::with(client, refresh, host.as_deref().unwrap_or(HOST), None, MINUTE)
    }

    /// Whose account it is.
    pub fn owner(&self) -> Result<auth::UserInfo, String> {
        auth::user_info(&self.inner.client, &self.token()?)
    }

    /// Talks to a stand-in for Gmail (tests), where a "minute" may be shorter.
    #[cfg(test)]
    pub fn on(host: &str, minute: Duration) -> Api {
        let client = ClientCreds::default();
        Api::with(client, String::new(), host, Some(("test".into(), Instant::now() + Duration::from_secs(3600))), minute)
    }

    /// The same account, for something nobody waits for: it leaves room for everything else.
    pub fn later(&self) -> Api {
        Api { inner: self.inner.clone(), rank: Some(Rank::Later) }
    }

    /// ... for something big that was asked for.
    fn many(&self) -> Api {
        Api { inner: self.inner.clone(), rank: Some(self.rank.map_or(Rank::Look, |r| r.min(Rank::Look))) }
    }

    /// The next place in the queue of changes. They're made one after the other, in the order
    /// they were asked for: "Undo" can't get there before what it undoes. (Ask for it before
    /// starting a thread, and wait in there.)
    pub fn turn(&self) -> Turn {
        Turn { inner: self.inner.clone(), n: self.inner.turns.next.fetch_add(1, SeqCst) }
    }

    /// All units used so far.
    #[cfg(test)]
    pub fn used(&self) -> f64 {
        *self.inner.used.lock().unwrap()
    }

    /// How long (s) a list has to wait until Gmail lets the app read on.
    pub fn held(&self) -> Option<f32> {
        let at = (*self.inner.held.lock().unwrap())?;
        Some(at.saturating_duration_since(Instant::now()).as_secs_f32())
    }

    #[cfg(test)]
    pub fn hold(&self, secs: u64) {
        *self.inner.held.lock().unwrap() = Some(Instant::now() + Duration::from_secs(secs));
    }

    /// Starts with a token we already have (straight after signing in).
    pub fn with_token(client: ClientCreds, refresh: String, access: String, expires_in: u64) -> Api {
        let api = Api::new(client, refresh);
        *api.inner.token.lock().unwrap() = Some((access, Instant::now() + Duration::from_secs(expires_in.saturating_sub(60))));
        api
    }

    pub fn token(&self) -> Result<String, String> {
        let mut g = self.inner.token.lock().unwrap();
        if let Some((t, exp)) = &*g {
            if Instant::now() < *exp {
                return Ok(t.clone());
            }
        }
        // (a sign-in that has ended stays that way: Google isn't asked every few seconds)
        if self.inner.over.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
            return Err(auth::REAUTH.into());
        }
        if cfg!(test) && self.inner.client.id.is_empty() {
            return Err(auth::REAUTH.into()); // (the stand-in doesn't renew sign-ins)
        }
        let mut tries = 0;
        let (t, secs) = loop {
            match auth::refresh_access(&self.inner.client, &self.inner.refresh) {
                Err(e) if is_network(&e) && tries < 2 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(400 * tries));
                }
                Err(e) if e == auth::REAUTH => {
                    *self.inner.over.lock().unwrap() = Some(Instant::now());
                    return Err(e);
                }
                r => break r?,
            }
        };
        *g = Some((t.clone(), Instant::now() + Duration::from_secs(secs.saturating_sub(60))));
        Ok(t)
    }

    /// Waits until the minute's units have room for the first of these requests (their prices),
    /// and says how many of them can go.
    fn spend(&self, rank: Rank, prices: &[f64]) -> usize {
        let rank = self.rank.map_or(rank, |r| r.min(rank));
        let start = Instant::now();
        let patience = self.inner.minute.mul_f64(rank.patience());
        // (a few at a time: not one by one)
        let few: f64 = prices.iter().take(5).sum();
        let mut waited = false;
        loop {
            let wait = {
                let mut spent = self.inner.spent.lock().unwrap();
                let now = Instant::now();
                spent.retain(|x| now.duration_since(x.0) < self.inner.minute);
                let room = rank.limit() - spent.iter().map(|x| x.1).sum::<f64>();
                if room >= few || start.elapsed() >= patience {
                    let mut sum = 0.0;
                    let n = prices.iter().enumerate().take_while(|(i, p)| {
                        sum += **p;
                        *i < 5 || sum <= room
                    });
                    let n = n.count();
                    let units: f64 = prices[..n].iter().sum();
                    spent.push((now, units));
                    *self.inner.used.lock().unwrap() += units;
                    if waited && rank == Rank::Look {
                        *self.inner.held.lock().unwrap() = None;
                    }
                    return n;
                }
                // until enough of what was used is a minute ago
                let mut need = few - room;
                let done = spent.iter().find(|x| {
                    need -= x.1;
                    need <= 0.0
                });
                done.map_or(self.inner.minute, |x| self.inner.minute.saturating_sub(now.duration_since(x.0)))
            };
            if rank == Rank::Look {
                *self.inner.held.lock().unwrap() = Some(Instant::now() + wait);
                waited = true;
            }
            trace(&format!("  waits {:.1} s for units ({rank:?})", wait.as_secs_f64()));
            std::thread::sleep(wait.min(patience.saturating_sub(start.elapsed())).clamp(Duration::from_millis(5), Duration::from_secs(1)));
        }
    }

    /// Gmail says the minute's units are used up: by the notifier, on another PC, or they were
    /// counted wrong here. What can wait does so from here on.
    fn used_up(&self) {
        let mut spent = self.inner.spent.lock().unwrap();
        let now = Instant::now();
        spent.retain(|x| now.duration_since(x.0) < self.inner.minute);
        let left = PER_MINUTE - spent.iter().map(|x| x.1).sum::<f64>();
        if left > 0.0 {
            // (when those were used isn't known: half a minute ago on average)
            spent.push((now.checked_sub(self.inner.minute / 2).unwrap_or(now), left));
            spent.sort_by_key(|x| x.0);
        }
    }

    fn invalidate(&self) {
        *self.inner.token.lock().unwrap() = None;
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let url = format!("{}/gmail/v1/users/me/{path}", self.inner.host);
        self.call(method, path, &url, Some((rank(method, path), cost(method, path))), body)
    }

    /// Google Calendar, for invitations (it has limits of its own, which are far away).
    pub fn calendar(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let host = if self.inner.host == HOST { CALENDAR } else { &self.inner.host };
        self.call(method, path, &format!("{host}/calendar/v3/{path}"), None, body).map_err(|e| match e.as_str() {
            // (the token is fine, it just isn't good for this)
            auth::REAUTH if self.token().is_ok() => auth::CALENDAR_ACCESS.into(),
            API_OFF => auth::CALENDAR_OFF.into(),
            _ => e,
        })
    }

    /// `price`: how much it matters and what it costs, for what counts against the minute's units.
    fn call(&self, method: &str, path: &str, url: &str, price: Option<(Rank, f64)>, body: Option<&Value>) -> Result<Value, String> {
        trace(&format!("{method} {path}"));
        let mut tries = 0;
        let mut refused: Option<Instant> = None;
        let sends = path == "messages/send" || path == "drafts/send";
        loop {
            tries += 1;
            if let Some((rank, units)) = price {
                self.spend(rank, &[units]);
            }
            let token = self.token()?;
            let auth = format!("Bearer {token}");
            let agent = auth::agent();
            // mail with big files needs longer than the usual 30 s on a slow connection
            let time = Some(match (method, body.map_or(0, big)) {
                ("GET", _) if url.contains("/attachments/") || url.contains("format=raw") => Duration::from_secs(600),
                (_, n) => Duration::from_secs(30 + n as u64 / 50_000),
            });
            let resp = match (method, body) {
                ("GET", _) => agent.get(url).config().timeout_global(time).build().header("Authorization", &auth).call(),
                ("DELETE", _) => agent.delete(url).header("Authorization", &auth).call(),
                ("POST", Some(b)) => agent.post(url).config().timeout_global(time).build().header("Authorization", &auth).send_json(b),
                ("POST", None) => agent.post(url).header("Authorization", &auth).header("Content-Length", "0").send_empty(),
                ("PUT", Some(b)) => agent.put(url).config().timeout_global(time).build().header("Authorization", &auth).send_json(b),
                ("PATCH", Some(b)) => agent.patch(url).header("Authorization", &auth).send_json(b),
                _ => return Err(format!("bad request {method}")),
            };
            let mut resp = match resp {
                Ok(r) => r,
                // sending isn't repeated once the request may have arrived: it could go out twice
                Err(e) if tries < 3 && (!sends || matches!(e, ureq::Error::HostNotFound | ureq::Error::ConnectionFailed)) => {
                    std::thread::sleep(Duration::from_millis(400 * tries));
                    let _ = e;
                    continue;
                }
                Err(e) => {
                    trace(&format!("  failed: {e}"));
                    return Err(format!("Network error: {e}"));
                }
            };
            trace(&format!("  {} {}", resp.status().as_u16(), url.rsplit('/').next().unwrap_or("")));
            let status = resp.status().as_u16();
            let text = match resp.body_mut().with_config().limit(128 * 1024 * 1024).read_to_string() {
                Ok(t) => t,
                // the connection broke halfway: half an answer is no answer
                Err(e) if method == "GET" => {
                    trace(&format!("  broke off: {e}"));
                    if tries < 3 && !matches!(e, ureq::Error::Timeout(_)) {
                        std::thread::sleep(Duration::from_millis(400 * tries));
                        continue;
                    }
                    return Err(format!("Network error: {e}"));
                }
                // a change that did go through; only its answer got lost
                Err(_) => String::new(),
            };
            if status == 401 && tries < 2 {
                self.invalidate();
                continue;
            }
            // refused without being done: again (there's room after a minute at the latest, unless
            // Gmail names another time)
            if rate_limited(status, &text) {
                let left = self.inner.minute.mul_f64(1.2).saturating_sub(refused.get_or_insert_with(Instant::now).elapsed());
                let pause = again_in(&text).unwrap_or_default().max(self.inner.minute / 60);
                if pause < left {
                    if minute_used_up(&text) {
                        self.used_up();
                    }
                    std::thread::sleep(pause);
                    tries -= 1;
                    continue;
                }
            }
            if status >= 500 && tries < 4 && !sends {
                std::thread::sleep(Duration::from_millis(600 * tries));
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(api_error(status, &text));
            }
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text).map_err(|e| format!("Bad answer from Gmail: {e}"));
        }
    }

    #[cfg(test)]
    pub fn ask(&self, path: &str) -> Result<Value, String> {
        self.get(path)
    }

    #[cfg(test)]
    pub fn put(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.post(path, body)
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        self.request("GET", path, None)
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.request("POST", path, Some(body))
    }

    /// Uploads a message (a "resumable upload"): `meta` starts it, then `raw` follows. After a
    /// connection that broke, Gmail is asked how much arrived, and it goes on from there: a big
    /// file gets through a bad connection, and a lost answer can't end in two copies.
    /// `progress` hears how much of it is out (0 to 1).
    /// Returns the answer, and the time at Gmail's end (unix ms).
    fn upload(&self, method: &str, path: &str, meta: &Value, raw: &[u8], progress: &dyn Fn(f32)) -> Result<(Value, i64), String> {
        let start = format!("{}/upload/gmail/v1/users/me/{path}?uploadType=resumable", self.inner.host);
        let meta = meta.to_string();
        let total = raw.len();
        // failures in a row; anything that arrives starts the count again
        let mut fails = 0u64;
        // since when Gmail says that there are no units left
        let mut refused: Option<Instant> = None;
        // 0.5, 1, 2, 4 s: longer breaks are up to the caller (see outbox.rs)
        let wait = |fails: u64| std::thread::sleep(Duration::from_millis(250 << fails.min(4)));
        'session: loop {
            trace(&format!("UPLOAD {method} {path} {total} bytes"));
            self.spend(Rank::Send, &[cost(method, path)]);
            let auth = format!("Bearer {}", self.token()?);
            let agent = auth::agent();
            let req = if method == "PUT" { agent.put(&start) } else { agent.post(&start) };
            let resp = req
                .config()
                .max_redirects(0)
                .build()
                .header("Authorization", &auth)
                .header("Content-Type", "application/json; charset=UTF-8")
                .header("X-Upload-Content-Type", "message/rfc822")
                .header("X-Upload-Content-Length", &total.to_string())
                .send(&meta);
            let mut resp = match resp {
                Ok(r) => r,
                Err(e) => {
                    trace(&format!("  failed: {e}"));
                    fails += 1;
                    if fails >= 4 {
                        return Err(format!("Network error: {e}"));
                    }
                    wait(fails);
                    continue;
                }
            };
            let status = resp.status().as_u16();
            let session = resp.headers().get("location").and_then(|l| l.to_str().ok()).map(String::from);
            let text = resp.body_mut().read_to_string().unwrap_or_default();
            trace(&format!("  {status}"));
            let session = match (status, session) {
                (200..=299, Some(s)) => s,
                (401, _) if fails == 0 => {
                    fails += 1;
                    self.invalidate();
                    continue;
                }
                (s, _) if rate_limited(s, &text) && refused.get_or_insert_with(Instant::now).elapsed() < self.inner.minute.mul_f64(1.2) => {
                    if minute_used_up(&text) {
                        self.used_up();
                    }
                    std::thread::sleep(self.inner.minute / 60);
                    continue;
                }
                (s, _) if s >= 500 => {
                    fails += 1;
                    if fails >= 5 {
                        return Err(api_error(status, &text));
                    }
                    wait(fails);
                    continue;
                }
                _ => return Err(api_error(status, &text)),
            };
            let mut at = 0;
            // after trouble: ask how much arrived before going on
            let mut ask = false;
            loop {
                let left = if ask { 0 } else { total - at };
                let range = if left == 0 { format!("bytes */{total}") } else { format!("bytes {at}-{}/{total}", total - 1) };
                let auth = format!("Bearer {}", self.token()?);
                let mut body = Watched { raw: &raw[..at + left], at, progress };
                let sent = agent
                    .put(&session)
                    .config()
                    .max_redirects(0)
                    // however long it takes, as long as it keeps moving
                    .timeout_global(None)
                    .timeout_connect(Some(Duration::from_secs(20)))
                    .timeout_per_write(Some(Duration::from_secs(30)))
                    .timeout_recv_response(Some(Duration::from_secs(60)))
                    .timeout_recv_body(Some(Duration::from_secs(30)))
                    .build()
                    .header("Authorization", &auth)
                    .header("Content-Type", "message/rfc822")
                    .header("Content-Length", &left.to_string())
                    .header("Content-Range", &range)
                    .send(ureq::SendBody::from_reader(&mut body));
                let answer = sent.map_err(|e| e.to_string()).and_then(|mut r| {
                    let get = |k: &str| r.headers().get(k).and_then(|x| x.to_str().ok()).map(String::from);
                    let (status, range) = (r.status().as_u16(), get("range"));
                    // (this PC's clock may be off by hours)
                    let time = get("date").and_then(|d| chrono::DateTime::parse_from_rfc2822(&d).ok()).map_or_else(|| chrono::Utc::now().timestamp_millis(), |d| d.timestamp_millis());
                    // (the answer to a finished upload is needed; one that breaks off is asked for again)
                    r.body_mut().read_to_string().map(|t| (status, range, t, time)).map_err(|e| e.to_string())
                });
                let (status, range, text, time) = match answer {
                    Ok(a) => a,
                    Err(e) => {
                        trace(&format!("  {range} failed: {e}"));
                        fails += 1;
                        if fails >= 5 {
                            return Err(format!("Network error: {e}"));
                        }
                        wait(fails);
                        ask = true;
                        continue;
                    }
                };
                trace(&format!("  {range:?} {status}"));
                match status {
                    200..=299 => {
                        progress(1.0);
                        return serde_json::from_str(&text).map(|v| (v, time)).map_err(|e| format!("Bad answer from Gmail: {e}"));
                    }
                    308 => {
                        // "bytes=0-524287" (nothing arrived yet: no such header)
                        let got = range.and_then(|r| r.rsplit('-').next()?.trim().parse::<usize>().ok()).map_or(0, |n| (n + 1).min(total));
                        if got > at {
                            fails = 0;
                        } else if !ask {
                            fails += 1;
                            if fails >= 5 {
                                return Err("Network error: the upload doesn't get through".into());
                            }
                            wait(fails);
                        }
                        (at, ask) = (got, false);
                    }
                    401 if fails < 2 => {
                        fails += 1;
                        self.invalidate();
                        ask = true;
                    }
                    // the upload was dropped at Gmail's end: from the start
                    404 | 410 if fails < 4 => {
                        fails += 1;
                        wait(fails);
                        continue 'session;
                    }
                    s if rate_limited(s, &text) && refused.get_or_insert_with(Instant::now).elapsed() < self.inner.minute.mul_f64(1.2) => {
                        if minute_used_up(&text) {
                            self.used_up();
                        }
                        std::thread::sleep(self.inner.minute / 60);
                        ask = true;
                    }
                    s if s >= 500 => {
                        fails += 1;
                        if fails >= 5 {
                            return Err(api_error(status, &text));
                        }
                        wait(fails);
                        ask = true;
                    }
                    _ => return Err(api_error(status, &text)),
                }
            }
        }
    }

    /// Several GETs in as few HTTP requests as possible (Gmail's batch endpoint). The answers
    /// come back in order; `None`: there's no such thing (any more).
    fn batch(&self, paths: &[String]) -> Result<Vec<Option<Value>>, String> {
        let mut out: Vec<Option<Value>> = vec![None; paths.len()];
        let mut todo: VecDeque<usize> = (0..paths.len()).collect();
        // failures in a row, and since when there are no units left
        let mut fails = 0;
        let mut refused: Option<Instant> = None;
        while let Some(&first) = todo.front() {
            let prices: Vec<f64> = todo.iter().take(25).map(|&i| cost("GET", &paths[i])).collect();
            let n = self.spend(rank("GET", &paths[first]), &prices);
            let chunk: Vec<usize> = todo.drain(..n).collect();
            trace(&format!("BATCH {}: {}", chunk.len(), paths[chunk[0]]));
            let (left, trouble) = match self.batch_once(paths, &chunk, &mut out) {
                Ok(x) => x,
                Err(e) if is_network(&e) => (chunk.clone(), e),
                Err(e) => return Err(e),
            };
            if trouble.is_empty() {
                fails = 0;
                continue;
            }
            trace(&format!("  {} of them again: {trouble}", left.len()));
            left.iter().rev().for_each(|i| todo.push_front(*i));
            if trouble.contains("Quota") || trouble.starts_with("429") || trouble.contains("ate limit") {
                if minute_used_up(&trouble) {
                    self.used_up();
                }
                if refused.get_or_insert_with(Instant::now).elapsed() > self.inner.minute.mul_f64(2.0) {
                    return Err(trouble);
                }
                std::thread::sleep(self.inner.minute / 60);
            } else {
                fails += 1;
                if fails >= 4 {
                    return Err(trouble);
                }
                std::thread::sleep(Duration::from_millis(300 << fails));
            }
        }
        Ok(out)
    }

    /// One request for `chunk` of the paths. Returns those that have to be asked for again, and
    /// why.
    fn batch_once(&self, paths: &[String], chunk: &[usize], out: &mut [Option<Value>]) -> Result<(Vec<usize>, String), String> {
        let boundary = "batch_gmailrs";
        let mut body = String::new();
        for &i in chunk {
            body += &format!("--{boundary}\r\nContent-Type: application/http\r\nContent-ID: <item{i}>\r\n\r\nGET /gmail/v1/users/me/{}\r\n\r\n", paths[i]);
        }
        body += &format!("--{boundary}--\r\n");
        let token = self.token()?;
        let resp = auth::agent()
            .post(format!("{}/batch/gmail/v1", if self.inner.host == HOST { "https://www.googleapis.com" } else { &self.inner.host }))
            .header("Authorization", &format!("Bearer {token}"))
            .header("Content-Type", &format!("multipart/mixed; boundary={boundary}"))
            .send(body.as_bytes());
        let mut resp = resp.map_err(|e| format!("Network error: {e}"))?;
        let status = resp.status().as_u16();
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let text = resp.body_mut().with_config().limit(256 * 1024 * 1024).read_to_string().map_err(|e| format!("Network error: {e}"))?;
        if status == 401 {
            self.invalidate();
        }
        if status == 401 || rate_limited(status, &text) || status >= 500 {
            return Ok((chunk.to_vec(), api_error(status, &text)));
        }
        if !(200..300).contains(&status) {
            return Err(api_error(status, &text));
        }
        let b = crate::mime::param(&ct, "boundary");
        let mut got: HashSet<usize> = HashSet::new();
        let mut trouble = String::new();
        for part in text.split(&format!("--{b}")) {
            let Some(cid) = part.find("Content-ID:").or_else(|| part.find("content-id:")) else { continue };
            let rest = &part[cid..];
            let Some(n) = rest.find("item").map(|p| &rest[p + 4..]) else { continue };
            let idx: usize = n.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(usize::MAX);
            if !chunk.contains(&idx) {
                continue;
            }
            let Some(http) = rest.find("HTTP/") else { continue };
            let inner = &rest[http..];
            let code: u16 = inner.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
            let json_start = inner.find("\r\n\r\n").map(|p| p + 4).or_else(|| inner.find("\n\n").map(|p| p + 2)).unwrap_or(inner.len());
            let json = inner[json_start..].trim();
            if code == 200 {
                out[idx] = serde_json::from_str(json).ok();
                got.insert(idx);
            } else if code >= 500 || code == 401 || rate_limited(code, json) {
                trouble = api_error(code, json);
            } else {
                got.insert(idx); // a real error (deleted meanwhile): it stays empty
            }
        }
        let left: Vec<usize> = chunk.iter().filter(|i| !got.contains(i)).copied().collect();
        if !left.is_empty() && trouble.is_empty() {
            trouble = "500 Gmail's answer isn't complete".into();
        }
        Ok((left, trouble))
    }

    // ------------------------------------------------------------------ reading

    /// The latest point of the mailbox's history that was heard of. What's asked for from now on
    /// is at least as new.
    pub fn at(&self) -> u64 {
        self.inner.at.load(SeqCst)
    }

    pub fn profile(&self) -> Result<(String, u64), String> {
        let v = self.get("profile")?;
        let at = number(&v, "historyId");
        self.inner.at.fetch_max(at, SeqCst);
        Ok((v.get("emailAddress").and_then(|x| x.as_str()).unwrap_or("").to_string(), at))
    }

    /// All labels, with unread and total counts, and how many conversations All Mail has.
    pub fn labels(&self) -> Result<(Vec<Label>, u32), String> {
        let v = self.get("labels")?;
        let list = v.get("labels").and_then(|l| l.as_array()).cloned().unwrap_or_default();
        let ids: Vec<String> = list.iter().filter_map(|l| l.get("id")?.as_str().map(String::from)).collect();
        let (full, all) = self.counts(&ids)?;
        Ok((list.iter().zip(full).map(|(l, f)| f.unwrap_or_else(|| label(l))).collect(), all))
    }

    /// Some labels with their counts (`None`: there's no such label any more), and how many
    /// conversations All Mail has: Gmail counts those of the mailbox without trash and spam.
    pub fn counts(&self, ids: &[String]) -> Result<(Vec<Option<Label>>, u32), String> {
        let mut paths: Vec<String> = ids.iter().map(|id| format!("labels/{}", auth::enc(id))).collect();
        paths.push("profile".into());
        let mut got = self.batch(&paths)?;
        let all = got.pop().flatten().and_then(|v| v.get("threadsTotal")?.as_u64()).unwrap_or(0) as u32;
        Ok((got.iter().map(|v| v.as_ref().map(label)).collect(), all))
    }

    /// Unread conversations in one label (for the account switcher's badges).
    pub fn unread_count(&self, label: &str) -> Result<u32, String> {
        let v = self.get(&format!("labels/{}", auth::enc(label)))?;
        Ok(v.get("threadsUnread").and_then(|x| x.as_u64()).unwrap_or(0) as u32)
    }

    /// One page of conversations: summaries, the next page's token and Gmail's estimate of
    /// how many there are.
    pub fn threads(&self, labels: &[&str], q: &str, page: Option<&str>, max: u32) -> Result<(Vec<ThreadSummary>, Option<String>, u32), String> {
        self.threads_in_steps(labels, q, page, max, &|_, _| true)
    }

    /// ... in steps: `part` gets the rows that are there so far (from the top, and the next
    /// page's token) while the others are still on their way, and says whether they're still
    /// wanted.
    pub fn threads_in_steps(&self, labels: &[&str], q: &str, page: Option<&str>, max: u32, part: &dyn Fn(Vec<ThreadSummary>, Option<String>) -> bool) -> Result<(Vec<ThreadSummary>, Option<String>, u32), String> {
        let at = self.at();
        let mut path = listed("threads", max, labels, q);
        if let Some(p) = page {
            path += &format!("&pageToken={}", auth::enc(p));
        }
        let v = self.get(&path)?;
        let ids: Vec<(String, u64)> = v.get("threads").and_then(|t| t.as_array()).into_iter().flatten().filter_map(|t| Some((t.get("id")?.as_str()?.to_string(), number(t, "historyId")))).collect();
        let next = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
        let est = v.get("resultSizeEstimate").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        // most rows are known already, and the list says which of them changed since
        let mut rows: HashMap<String, ThreadSummary> = HashMap::new();
        {
            let mut known = self.inner.known.lock().unwrap();
            let (n, known) = &mut *known;
            *n += 1;
            for (id, h) in &ids {
                if let Some(k) = known.get_mut(id).filter(|k| *h > 0 && k.1.history_id >= *h) {
                    (k.0, k.1.history_id) = (*n, k.1.history_id.max(at));
                    rows.insert(id.clone(), k.1.clone());
                }
            }
        }
        let mut missing: Vec<String> = ids.iter().map(|x| &x.0).filter(|id| !rows.contains_key(*id)).cloned().collect();
        let alone = if missing.len() >= 8 { self.alone()? } else { HashSet::new() };
        // first what fits the window
        let mut n = ids.iter().take(24).filter(|x| missing.contains(&x.0)).count();
        while !missing.is_empty() {
            let step: Vec<String> = missing.drain(..n.min(missing.len())).collect();
            n = 25;
            for r in self.rows(&step, &alone)? {
                rows.insert(r.id.clone(), r);
            }
            if !missing.is_empty() {
                let far = ids.iter().position(|x| missing.contains(&x.0)).unwrap_or(ids.len());
                let there = ids[..far].iter().filter_map(|x| rows.get(&x.0).cloned()).collect();
                if !part(there, next.clone()) {
                    return Err(NOT_WANTED.into());
                }
            }
        }
        Ok((ids.iter().filter_map(|x| rows.remove(&x.0)).collect(), next, est))
    }

    /// Conversations of one message, among the newest mail: their row costs half as much when
    /// that message is asked for instead. (A conversation has the id of its first message.)
    fn alone(&self) -> Result<HashSet<String>, String> {
        let v = self.get("messages?maxResults=500")?;
        let mut n: HashMap<&str, (usize, bool)> = HashMap::new();
        for m in v.get("messages").and_then(|m| m.as_array()).into_iter().flatten() {
            let (id, thread) = (m["id"].as_str().unwrap_or(""), m["threadId"].as_str().unwrap_or(""));
            let x = n.entry(thread).or_default();
            *x = (x.0 + 1, x.1 || id == thread);
        }
        Ok(n.into_iter().filter(|(_, (n, first))| *n == 1 && *first).map(|(t, _)| t.to_string()).collect())
    }

    /// Rows from Gmail, whatever is known here. (Conversations that are gone are left out.)
    pub fn summaries(&self, ids: &[String]) -> Result<Vec<ThreadSummary>, String> {
        self.rows(ids, &HashSet::new())
    }

    fn rows(&self, ids: &[String], alone: &HashSet<String>) -> Result<Vec<ThreadSummary>, String> {
        // (without that they couldn't be kept up to date with the history)
        let at = match self.at() {
            0 => self.profile()?.1,
            at => at,
        };
        let paths: Vec<String> = ids.iter().map(|id| format!("{}/{id}?format=metadata&{META_HEADERS}", if alone.contains(id) { "messages" } else { "threads" })).collect();
        let mut got: Vec<Option<ThreadSummary>> = self.batch(&paths)?.iter().map(|v| v.as_ref().and_then(crate::mime::summary)).collect();
        // (that first message was deleted this very moment, but others may be left)
        let again: Vec<usize> = (0..ids.len()).filter(|&i| got[i].is_none() && alone.contains(&ids[i])).collect();
        if !again.is_empty() {
            let paths: Vec<String> = again.iter().map(|&i| format!("threads/{}?format=metadata&{META_HEADERS}", ids[i])).collect();
            for (i, v) in again.into_iter().zip(self.batch(&paths)?) {
                got[i] = v.as_ref().and_then(crate::mime::summary);
            }
        }
        let mut rows: Vec<ThreadSummary> = got.into_iter().flatten().collect();
        rows.iter_mut().for_each(|r| r.history_id = r.history_id.max(at));
        self.know(&rows);
        Ok(rows)
    }

    /// Remembers rows: these are the way Gmail has them.
    pub fn know(&self, rows: &[ThreadSummary]) {
        let mut known = self.inner.known.lock().unwrap();
        let (n, known) = &mut *known;
        *n += 1;
        for r in rows.iter().filter(|r| r.history_id > 0) {
            if known.get(&r.id).is_none_or(|k| k.1.history_id <= r.history_id) {
                known.insert(r.id.clone(), (*n, r.clone()));
            }
        }
        if known.len() > 4000 {
            let mut used: Vec<u64> = known.values().map(|k| k.0).collect();
            used.sort_unstable();
            let old = used[used.len() - 2500];
            known.retain(|_, k| k.0 >= old);
        }
    }

    /// A conversation's row the way Gmail had it last.
    pub fn row(&self, id: &str) -> Option<ThreadSummary> {
        self.inner.known.lock().unwrap().1.get(id).map(|k| k.1.clone())
    }

    /// The mailbox's history is known up to here.
    pub fn reached(&self, at: u64) {
        self.inner.at.fetch_max(at, SeqCst);
    }

    /// Something is done to this conversation: its row isn't right any more.
    fn forget(&self, thread: &str) {
        self.inner.known.lock().unwrap().1.remove(thread);
    }

    pub fn thread(&self, id: &str) -> Result<Thread, String> {
        let at = self.at();
        let whole = |messages: Vec<Message>, h: u64| {
            let subject = messages.iter().map(|m| m.subject.clone()).find(|s| !s.is_empty()).unwrap_or_default();
            Thread { id: id.to_string(), subject, messages, history_id: h.max(at), lacks: vec![], hidden: 0 }
        };
        // a conversation of one message costs half as much this way
        if let Some(m) = self.row(id).filter(|r| r.messages.len() == 1 && at > 0 && r.history_id >= at).map(|r| r.messages[0].id.clone()) {
            match self.get(&format!("messages/{m}?format=full")) {
                Ok(v) if v["threadId"] == id => return Ok(self.with_invitation(whole(vec![crate::mime::message(&v)], number(&v, "historyId")))),
                Err(e) if !is_gone(&e) => return Err(e),
                _ => {}
            }
        }
        let v = self.get(&format!("threads/{id}?format=full"))?;
        Ok(self.with_invitation(whole(v.get("messages").and_then(|m| m.as_array()).into_iter().flatten().map(crate::mime::message).collect(), number(&v, "historyId"))))
    }

    /// Adds messages to a conversation that has everything else.
    pub fn complete(&self, mut t: Thread, missing: &[String]) -> Result<Thread, String> {
        t.lacks.retain(|m| !missing.contains(m));
        for id in missing {
            match self.get(&format!("messages/{id}?format=full")) {
                Ok(v) => {
                    t.messages.retain(|m| m.id != *id);
                    t.messages.push(crate::mime::message(&v));
                }
                Err(e) if is_gone(&e) => {} // (a draft that was saved again meanwhile)
                Err(e) => return Err(e),
            }
        }
        t.messages.sort_by_key(|m| m.date);
        Ok(self.with_invitation(t))
    }

    pub fn message_meta(&self, id: &str) -> Result<Value, String> {
        self.get(&format!("messages/{id}?format=metadata&metadataHeaders=From&metadataHeaders=Subject"))
    }

    /// Fetches the calendar files of invitations, which don't come with the message. (Only the
    /// newest one in a conversation matters.)
    fn with_invitation(&self, mut t: Thread) -> Thread {
        if let Some(m) = t.messages.iter_mut().rev().find(|m| m.attachments.iter().any(Attachment::is_calendar)).filter(|m| m.calendar.is_none()) {
            let a = m.attachments.iter().filter(|a| a.is_calendar()).max_by_key(|a| a.mime == "text/calendar");
            if let Some(a) = a.filter(|a| a.size < 1_000_000).cloned() {
                m.calendar = self.attachment(&m.id, &a.id).ok().map(|b| crate::mime::calendar(&b, &a.charset));
            }
        }
        t
    }

    /// The newest messages with files, and those with an invitation.
    pub fn with_files(&self) -> Result<Found, String> {
        let api = Api { inner: self.inner.clone(), rank: Some(Rank::Extra) };
        let mut from = String::new();
        let mut find = |q: &str| -> Result<HashSet<String>, String> {
            let v = api.get(&format!("messages?maxResults=500&q={}", auth::enc(q)))?;
            let ids: Vec<&str> = v["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).collect();
            if v["nextPageToken"].is_string() {
                let first = ids.iter().min_by_key(|i| (i.len(), **i)).map_or("", |i| *i);
                if (first.len(), first) > (from.len(), from.as_str()) {
                    from = first.to_string();
                }
            }
            Ok(ids.into_iter().map(String::from).collect())
        };
        let (files, events) = (find("has:attachment")?, find("filename:ics")?);
        Ok(Found { files, events, from })
    }

    /// The names of these messages' files.
    pub fn file_names(&self, ids: &[String]) -> Result<Vec<(String, Vec<Clip>)>, String> {
        let part = "mimeType,filename,headers,body(size,attachmentId)";
        let fields = (0..5).fold(part.to_string(), |inside, _| format!("{part},parts({inside})"));
        let fields = auth::enc(&format!("id,payload({fields})"));
        let paths: Vec<String> = ids.iter().map(|id| format!("messages/{id}?format=full&fields={fields}")).collect();
        let api = Api { inner: self.inner.clone(), rank: Some(Rank::Extra) };
        let got = api.batch(&paths)?;
        // (a message that's gone has none)
        Ok(ids.iter().zip(got).map(|(id, v)| (id.clone(), v.map(|v| crate::clips::files_of(&crate::mime::message(&v))).unwrap_or_default())).collect())
    }

    /// (`WHOLE`: the message itself, as a file)
    pub fn attachment(&self, msg: &str, att: &str) -> Result<Vec<u8>, String> {
        if att == WHOLE {
            return self.raw(msg);
        }
        let v = self.get(&format!("messages/{msg}/attachments/{att}"))?;
        bytes(&v, "data")
    }

    /// The raw message, for "Download message" / "Show original".
    pub fn raw(&self, msg: &str) -> Result<Vec<u8>, String> {
        let v = self.get(&format!("messages/{msg}?format=raw"))?;
        bytes(&v, "raw")
    }

    /// What happened since `start`. The rows that are known here are brought up to date with it.
    pub fn history(&self, start: u64) -> Result<History, HistoryErr> {
        let mut page: Option<String> = None;
        let mut h = History { start, history_id: start, ..Default::default() };
        loop {
            let mut path = format!("history?startHistoryId={start}&maxResults=500");
            if let Some(p) = &page {
                path += &format!("&pageToken={}", auth::enc(p));
            }
            let v = match self.get(&path) {
                Ok(v) => v,
                Err(e) if is_gone(&e) => return Err(HistoryErr::Expired),
                Err(e) => return Err(HistoryErr::Other(e)),
            };
            h.history_id = h.history_id.max(number(&v, "historyId"));
            for rec in v.get("history").and_then(|x| x.as_array()).into_iter().flatten() {
                let at = number(rec, "id");
                for (kind, what) in [("messagesAdded", 0), ("labelsAdded", 1), ("labelsRemoved", 1), ("messagesDeleted", 2)] {
                    for a in rec.get(kind).and_then(|x| x.as_array()).into_iter().flatten() {
                        let Some(m) = a.get("message") else { continue };
                        let (id, thread) = (m["id"].as_str().unwrap_or("").to_string(), m["threadId"].as_str().unwrap_or("").to_string());
                        let (has, moved) = (strings(&m["labelIds"]), strings(&a["labelIds"]));
                        h.labels.extend(has.iter().chain(&moved).cloned());
                        if what == 0 {
                            h.added.push((id.clone(), has.clone()));
                        }
                        let what = match what {
                            0 => What::Added(has),
                            1 => What::Labels(has),
                            _ => What::Gone,
                        };
                        h.threads.entry(thread).or_default().push(Change { at, msg: id, what });
                    }
                }
            }
            page = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
            if page.is_none() {
                break;
            }
        }
        self.inner.at.fetch_max(h.history_id, SeqCst);
        let mut known = self.inner.known.lock().unwrap();
        known.1.retain(|id, k| {
            let r = &mut k.1;
            let what = h.threads.get(id).map_or(&[][..], |w| w);
            // (a row that can't be brought up to date is asked for when a list has it)
            follow(&mut r.history_id, &mut r.messages, h.start, h.history_id, what).is_ok() && !r.messages.is_empty() || what.is_empty()
        });
        drop(known);
        Ok(h)
    }

    /// Who was written to last: their addresses, and how often and when (unix ms). For what's
    /// suggested in the To box; it takes its time.
    pub fn written_to(&self, messages: u32) -> Result<(Vec<Address>, HashMap<String, (u32, i64)>), String> {
        let ids = self.message_ids(&["SENT"], "", messages)?;
        let paths: Vec<String> = ids.iter().map(|m| format!("messages/{}?format=metadata&metadataHeaders=To&metadataHeaders=Cc&metadataHeaders=Bcc", m.0)).collect();
        let (mut who, mut often): (Vec<Address>, HashMap<String, (u32, i64)>) = Default::default();
        for v in self.batch(&paths)?.into_iter().flatten() {
            let date = number(&v, "internalDate") as i64;
            for h in v.pointer("/payload/headers").and_then(|h| h.as_array()).into_iter().flatten() {
                for a in crate::mime::parse_addresses(h["value"].as_str().unwrap_or("")).into_iter().filter(|a| a.valid()) {
                    let x = often.entry(a.email.to_lowercase()).or_default();
                    *x = (x.0 + 1, x.1.max(date));
                    match who.iter_mut().find(|w| w.is(&a.email)) {
                        Some(w) if w.name.is_empty() => w.name = a.name,
                        Some(_) => {}
                        None => who.push(a),
                    }
                }
            }
        }
        Ok((who, often))
    }

    // ------------------------------------------------------------------ changing

    /// Every message of these conversations, for those that are known well enough; and the others.
    fn messages_of(&self, threads: &[String]) -> (Vec<String>, Vec<String>) {
        let (at, known) = (self.at(), self.inner.known.lock().unwrap());
        let (mut messages, mut others) = (vec![], vec![]);
        for id in threads {
            match known.1.get(id).filter(|k| at > 0 && k.1.history_id >= at) {
                Some(k) => messages.extend(k.1.messages.iter().map(|m| m.id.clone())),
                None => others.push(id.clone()),
            }
        }
        (messages, others)
    }

    /// The same change to any number of messages at once.
    pub fn modify_messages(&self, ids: &[String], add: &[&str], remove: &[&str]) -> Result<(), String> {
        // (a few are cheaper one by one)
        if ids.len() <= 3 && !add.iter().chain(remove).any(|l| *l == "TRASH" || *l == "SPAM") {
            return ids.iter().try_for_each(|id| self.modify_message(id, add, remove));
        }
        for some in ids.chunks(1000) {
            self.post("messages/batchModify", &json!({ "ids": some, "addLabelIds": add, "removeLabelIds": remove }))?;
        }
        Ok(())
    }

    /// Changes the labels of whole conversations.
    pub fn modify_threads(&self, ids: &[String], add: &[&str], remove: &[&str]) -> Result<(), String> {
        let mut left = ids.to_vec();
        if ids.len() > 4 {
            // all of them in one request
            let (messages, others) = self.messages_of(ids);
            self.modify_messages(&messages, add, remove)?;
            left = others;
        }
        if let (true, [], [label]) = (left.len() > 10, add, remove) {
            let label: &str = label;
            // taking a label away: whatever has it can be listed
            let of: HashSet<&String> = left.iter().collect();
            let has: Vec<String> = self.message_ids(&[label], "", 20_000)?.into_iter().filter(|m| of.contains(&m.1)).map(|m| m.0).collect();
            return self.modify_messages(&has, add, remove);
        }
        let api = if left.len() > 10 { self.many() } else { self.clone() };
        for id in &left {
            api.post(&format!("threads/{id}/modify"), &json!({ "addLabelIds": add, "removeLabelIds": remove }))?;
        }
        Ok(())
    }

    /// Changes the labels of every message a search finds.
    pub fn modify_found(&self, labels: &[&str], q: &str, add: &[&str], remove: &[&str]) -> Result<(), String> {
        let ids: Vec<String> = self.message_ids(labels, q, 20_000)?.into_iter().map(|m| m.0).collect();
        self.modify_messages(&ids, add, remove)
    }

    pub fn modify_message(&self, id: &str, add: &[&str], remove: &[&str]) -> Result<(), String> {
        self.post(&format!("messages/{id}/modify"), &json!({ "addLabelIds": add, "removeLabelIds": remove })).map(|_| ())
    }

    /// The same change to conversations whose messages aren't known here, any number of them.
    /// (With `only`: to their messages with that label.) What it really changes is noted before
    /// it does, and the same `swaps` given to [`Api::unsweep`] take back exactly that.
    pub fn sweep(&self, threads: &[String], only: Option<&str>, add: &[String], remove: &[String], swaps: &Swaps) -> Result<(), String> {
        let api = self.many();
        let of: HashSet<&str> = threads.iter().map(|t| t.as_str()).collect();
        // (5 units for 500 messages; the conversations one by one would be 10 each)
        let with = |label: Option<&str>| -> Result<Vec<(String, String)>, String> {
            let labels: Vec<&str> = label.into_iter().collect();
            Ok(api.message_ids(&labels, "in:anywhere", u32::MAX)?.into_iter().filter(|m| of.contains(m.1.as_str())).collect())
        };
        let known = swaps.lock().unwrap().clone();
        let todo = match known {
            // (the connection broke after they were found)
            Some(t) => t,
            None => {
                let ours: Option<HashSet<String>> = match only {
                    Some(l) => Some(with(Some(l))?.into_iter().map(|m| m.0).collect()),
                    None => None,
                };
                let ours = |m: &(String, String)| ours.as_ref().is_none_or(|o| o.contains(&m.0));
                let mut todo = vec![];
                for l in remove {
                    todo.push(Swap { label: l.clone(), add: false, ids: with(Some(l))?.into_iter().filter(ours).map(|m| m.0).collect() });
                }
                if !add.is_empty() {
                    let all: Vec<(String, String)> = with(only)?;
                    for l in add {
                        let has = with(Some(l))?;
                        let mut ids: Vec<&(String, String)> = vec![];
                        if l == "STARRED" {
                            // one star is enough for a conversation: its newest message gets it
                            let mut done: HashSet<&str> = has.iter().map(|m| m.1.as_str()).collect();
                            ids.extend(all.iter().filter(|m| done.insert(m.1.as_str())));
                        } else {
                            let has: HashSet<&str> = has.iter().map(|m| m.0.as_str()).collect();
                            ids.extend(all.iter().filter(|m| !has.contains(m.0.as_str())));
                        }
                        todo.push(Swap { label: l.clone(), add: true, ids: ids.into_iter().map(|m| m.0.clone()).collect() });
                    }
                }
                *swaps.lock().unwrap() = Some(todo.clone());
                todo
            }
        };
        todo.iter().try_for_each(|s| api.swap(s, s.add))
    }

    /// Takes back what a [`Api::sweep`] did.
    pub fn unsweep(&self, swaps: &Swaps) -> Result<(), String> {
        let todo = swaps.lock().unwrap().clone().unwrap_or_default();
        todo.iter().rev().try_for_each(|s| self.many().swap(s, !s.add))
    }

    fn swap(&self, s: &Swap, add: bool) -> Result<(), String> {
        let l = [s.label.as_str()];
        if add { self.modify_messages(&s.ids, &l, &[]) } else { self.modify_messages(&s.ids, &[], &l) }
    }

    /// Moves one message to the trash, or takes it back out.
    pub fn trash_message(&self, id: &str, undo: bool) -> Result<(), String> {
        self.request("POST", &format!("messages/{id}/{}", if undo { "untrash" } else { "trash" }), None).map(|_| ())
    }

    /// Adds a message to the inbox without sending it. Returns its conversation.
    #[cfg(test)]
    pub fn put_in_inbox(&self, raw: &[u8]) -> Result<String, String> {
        let v = self.post("messages", &serde_json::json!({ "raw": crate::mime::b64url(raw), "labelIds": ["INBOX"] }))?;
        Ok(v.get("threadId").and_then(|x| x.as_str()).unwrap_or("").to_string())
    }

    /// Conversations into the trash, or out of it. (Into it also takes them out of the inbox; out
    /// of it doesn't put them back there.)
    pub fn trash_threads(&self, ids: &[String], undo: bool) -> Result<(), String> {
        let mut left = ids.to_vec();
        if ids.len() > 3 {
            // (the label does the same, and all of them take one request)
            let (messages, others) = self.messages_of(ids);
            if undo { self.modify_messages(&messages, &[], &["TRASH"])? } else { self.modify_messages(&messages, &["TRASH"], &[])? }
            left = others;
        }
        let api = if left.len() > 10 { self.many() } else { self.clone() };
        for id in &left {
            api.request("POST", &format!("threads/{id}/{}", if undo { "untrash" } else { "trash" }), None)?;
        }
        Ok(())
    }

    /// Gone for good: what's in the trash or spam (`label`) of these conversations, or all there
    /// is in it. (Not the conversations as such: one can have messages in the inbox as well.)
    pub fn delete_forever(&self, label: &str, threads: Option<&[String]>) -> Result<(), String> {
        let of: Option<HashSet<&String>> = threads.map(|t| t.iter().collect());
        let ids: Vec<String> = self.message_ids(&[label], "", 50_000)?.into_iter().filter(|m| of.as_ref().is_none_or(|o| o.contains(&m.1))).map(|m| m.0).collect();
        self.delete_messages(&ids)
    }

    /// Deletes messages for good.
    pub fn delete_messages(&self, ids: &[String]) -> Result<(), String> {
        for some in ids.chunks(1000) {
            self.post("messages/batchDelete", &json!({ "ids": some }))?;
        }
        Ok(())
    }

    /// Saves a message as a draft, in place of the draft `old` if there's one.
    pub fn save_draft(&self, old: Option<&str>, raw: &[u8], thread: Option<&str>, progress: &dyn Fn(f32)) -> Result<DraftRef, String> {
        let meta = |thread: Option<&str>| match thread {
            Some(t) => json!({ "message": { "threadId": t } }),
            None => json!({ "message": {} }),
        };
        let save = |thread: Option<&str>| match old {
            // deleted somewhere else meanwhile: save it as a new one
            Some(id) => match self.upload("PUT", &format!("drafts/{}", auth::enc(id)), &meta(thread), raw, progress) {
                Err(e) if is_gone(&e) => self.upload("POST", "drafts", &meta(thread), raw, progress),
                r => r,
            },
            None => self.upload("POST", "drafts", &meta(thread), raw, progress),
        };
        let (v, at) = match save(thread) {
            // the conversation it answers was deleted: it still has to be written down somewhere
            Err(e) if thread.is_some() && (is_gone(&e) || e.contains("threadId")) => save(None)?,
            r => r?,
        };
        let get = |p: &str| v.pointer(p).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let d = DraftRef { id: get("/id"), msg: get("/message/id"), thread: get("/message/threadId"), at };
        self.forget(&d.thread);
        if d.id.is_empty() { Err("Bad answer from Gmail: no draft".into()) } else { Ok(d) }
    }

    pub fn delete_draft(&self, id: &str) -> Result<(), String> {
        self.request("DELETE", &format!("drafts/{id}"), None).map(|_| ())
    }

    /// The draft id belonging to a message in the Drafts label.
    pub fn draft_for_message(&self, msg_id: &str) -> Result<Option<String>, String> {
        let mut page: Option<String> = None;
        loop {
            let mut path = "drafts?maxResults=500".to_string();
            if let Some(p) = &page {
                path += &format!("&pageToken={}", auth::enc(p));
            }
            let v = self.get(&path)?;
            for d in v.get("drafts").and_then(|x| x.as_array()).into_iter().flatten() {
                if d.pointer("/message/id").and_then(|x| x.as_str()) == Some(msg_id) {
                    return Ok(d.get("id").and_then(|x| x.as_str()).map(String::from));
                }
            }
            page = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
            if page.is_none() {
                return Ok(None);
            }
        }
    }

    pub fn create_label(&self, name: &str) -> Result<Label, String> {
        let v = self.post("labels", &json!({ "name": name, "labelListVisibility": "labelShow", "messageListVisibility": "show" }))?;
        Ok(Label {
            id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            name: name.to_string(),
            system: false,
            list_visibility: "labelShow".into(),
            ..Default::default()
        })
    }

    /// Renames a label, or changes its color or whether it's in the label list.
    pub fn update_label(&self, id: &str, body: &Value) -> Result<(), String> {
        self.request("PATCH", &format!("labels/{}", auth::enc(id)), Some(body)).map(|_| ())
    }

    /// Deletes a label (the mail keeps everything else).
    pub fn delete_label(&self, id: &str) -> Result<(), String> {
        self.request("DELETE", &format!("labels/{}", auth::enc(id)), None).map(|_| ())
    }

    /// Sends a saved draft. When the connection breaks before the answer is there, nobody knows
    /// whether it went out: [`Api::has_draft`] tells (a draft that was sent is gone).
    pub fn send_draft(&self, id: &str) -> Result<SentRef, String> {
        let v = self.post("drafts/send", &json!({ "id": id }))?;
        let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        self.forget(&get("threadId"));
        Ok(SentRef { msg: get("id"), thread: get("threadId") })
    }

    /// Whether a draft is still there.
    pub fn has_draft(&self, id: &str) -> Result<bool, String> {
        self.draft_labels(id).map(|l| l.is_some())
    }

    /// The labels of a draft's message, if it's still there.
    pub fn draft_labels(&self, id: &str) -> Result<Option<Vec<String>>, String> {
        match self.get(&format!("drafts/{}?format=minimal", auth::enc(id))) {
            Ok(v) => Ok(Some(v.pointer("/message/labelIds").and_then(|l| l.as_array()).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect())),
            Err(e) if is_gone(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The last message sent in a conversation since `since` (unix ms).
    pub fn sent_in(&self, thread: &str, since: i64) -> Result<Option<String>, String> {
        let v = match self.get(&format!("threads/{}?format=minimal", auth::enc(thread))) {
            Err(e) if is_gone(&e) => return Ok(None),
            r => r?,
        };
        let sent = |m: &&Value| m["labelIds"].as_array().is_some_and(|l| l.iter().any(|x| x == "SENT")) && m["internalDate"].as_str().and_then(|d| d.parse::<i64>().ok()).is_some_and(|d| d >= since);
        Ok(v["messages"].as_array().into_iter().flatten().rev().find(sent).and_then(|m| m["id"].as_str()).map(String::from))
    }

    // ------------------------------------------------------------------ settings
    // Reading works with the mail scope; changing filters or the vacation responder needs
    // gmail.settings.basic, which accounts signed in before it was asked for don't have yet.

    pub fn filters(&self) -> Result<Vec<Value>, String> {
        let v = self.get("settings/filters")?;
        Ok(v.get("filter").and_then(|f| f.as_array()).cloned().unwrap_or_default())
    }

    pub fn create_filter(&self, body: &Value) -> Result<Value, String> {
        self.post("settings/filters", body).map_err(more_access)
    }

    pub fn delete_filter(&self, id: &str) -> Result<(), String> {
        self.request("DELETE", &format!("settings/filters/{}", auth::enc(id)), None).map(|_| ()).map_err(more_access)
    }

    /// The addresses this account's mail may be forwarded to (they said yes to it).
    pub fn forwards(&self) -> Result<Vec<String>, String> {
        let v = self.get("settings/forwardingAddresses")?;
        Ok(v["forwardingAddresses"].as_array().into_iter().flatten().filter(|a| a["verificationStatus"] == "accepted").filter_map(|a| a["forwardingEmail"].as_str().map(String::from)).collect())
    }

    /// The name others see on this account's mail ("Send mail as"; empty: the account's own).
    pub fn sent_name(&self) -> Result<String, String> {
        let v = self.get("settings/sendAs")?;
        let own = v["sendAs"].as_array().into_iter().flatten().find(|s| s["isPrimary"] == true);
        Ok(own.and_then(|s| s["displayName"].as_str()).unwrap_or("").trim().to_string())
    }

    pub fn set_sent_name(&self, me: &str, name: &str) -> Result<(), String> {
        self.request("PATCH", &format!("settings/sendAs/{}", auth::enc(me)), Some(&json!({ "displayName": name }))).map(|_| ()).map_err(more_access)
    }

    /// How many conversations a search finds, and whether there are more than that (up to 500
    /// are counted, with one request).
    pub fn found(&self, q: &str) -> Result<(u32, bool), String> {
        let v = self.get(&format!("{}&fields=threads/id,nextPageToken", listed("threads", 500, &[], q)))?;
        Ok((v["threads"].as_array().map_or(0, |a| a.len() as u32), v["nextPageToken"].is_string()))
    }

    pub fn vacation(&self) -> Result<Value, String> {
        self.get("settings/vacation")
    }

    pub fn set_vacation(&self, body: &Value) -> Result<(), String> {
        self.request("PUT", "settings/vacation", Some(body)).map(|_| ()).map_err(more_access)
    }

    /// Exactly how many threads match, up to 500 (one id-only request; Gmail's own
    /// resultSizeEstimate is often just "201").
    pub fn count_threads(&self, labels: &[&str]) -> Result<u32, String> {
        let v = self.get(&format!("{}&fields=threads/id", listed("threads", 500, labels, "")))?;
        Ok(v.get("threads").and_then(|t| t.as_array()).map_or(0, |a| a.len() as u32))
    }

    /// All ids in a list, page after page, up to `max`.
    fn all(&self, kind: &str, labels: &[&str], q: &str, max: usize) -> Result<Vec<Value>, String> {
        let mut out: Vec<Value> = vec![];
        let mut page: Option<String> = None;
        loop {
            let mut path = listed(kind, (max - out.len()).min(500) as u32, labels, q);
            if let Some(p) = &page {
                path += &format!("&pageToken={}", auth::enc(p));
            }
            let mut v = self.get(&path)?;
            if let Some(Value::Array(a)) = v.get_mut(kind).map(Value::take) {
                out.extend(a);
            }
            page = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
            if page.is_none() || out.len() >= max {
                return Ok(out);
            }
        }
    }

    /// Every conversation matching a search (for "Select all conversations that match").
    pub fn all_thread_ids(&self, labels: &[&str], q: &str) -> Result<Vec<String>, String> {
        Ok(self.all("threads", labels, q, 20_000)?.iter().filter_map(|t| t.get("id")?.as_str().map(String::from)).collect())
    }

    /// ... and every message: its id and its conversation's.
    pub fn message_ids(&self, labels: &[&str], q: &str, max: u32) -> Result<Vec<(String, String)>, String> {
        Ok(self.all("messages", labels, q, max as usize)?.iter().filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), m.get("threadId")?.as_str()?.to_string()))).collect())
    }
}

/// A label that messages got or lost.
#[derive(Clone, Debug)]
pub struct Swap {
    pub label: String,
    pub add: bool,
    pub ids: Vec<String>,
}

/// What a [`Api::sweep`] changed, once that's found out.
pub type Swaps = Arc<Mutex<Option<Vec<Swap>>>>;

/// The path of a list of threads or messages.
fn listed(kind: &str, max: u32, labels: &[&str], q: &str) -> String {
    let mut path = format!("{kind}?maxResults={max}");
    for l in labels {
        path += &format!("&labelIds={}", auth::enc(l));
    }
    if !q.is_empty() {
        path += &format!("&q={}", auth::enc(&crate::find::for_gmail(q)));
    }
    // Spam and Trash only list when asked for
    if labels.iter().any(|l| *l == "SPAM" || *l == "TRASH") || q.contains("in:spam") || q.contains("in:trash") || q.contains("in:anywhere") {
        path += "&includeSpamTrash=true";
    }
    path
}

/// Gmail writes its long numbers as text.
fn number(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(|x| x.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

fn label(v: &Value) -> Label {
    let n = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    Label {
        id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        name: v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        system: v.get("type").and_then(|x| x.as_str()) == Some("system"),
        threads_unread: n("threadsUnread"),
        threads_total: n("threadsTotal"),
        messages_total: n("messagesTotal"),
        color: v.get("color").and_then(|c| Some((c.get("backgroundColor")?.as_str()?.to_string(), c.get("textColor")?.as_str()?.to_string()))),
        list_visibility: v.get("labelListVisibility").and_then(|x| x.as_str()).unwrap_or("labelShow").to_string(),
        not_on_rows: v.get("messageListVisibility").and_then(|x| x.as_str()) == Some("hide"),
    }
}

fn api_error(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or(body).to_string();
    let reason = v.pointer("/error/details/0/reason").and_then(|m| m.as_str()).unwrap_or("");
    if reason == "SERVICE_DISABLED" || msg.contains("has not been used in project") || msg.contains("it is disabled") {
        return API_OFF.to_string();
    }
    if status == 403 && (reason == "ACCESS_TOKEN_SCOPE_INSUFFICIENT" || msg.contains("insufficient")) {
        return auth::REAUTH.to_string();
    }
    format!("{status} {msg}")
}

/// A settings change refused for want of the settings permission: say how to give it.
fn more_access(e: String) -> String {
    if e == auth::REAUTH { auth::MORE_ACCESS.to_string() } else { e }
}

/// The Cloud Console page that switches the Gmail API on for this OAuth client's project.
pub fn enable_url(client: &ClientCreds) -> String {
    let project = client.id.split('-').next().unwrap_or("");
    format!("https://console.cloud.google.com/apis/library/gmail.googleapis.com?project={project}")
}

/// The size of the mail in a request.
fn big(body: &Value) -> usize {
    body.get("raw").or_else(|| body.pointer("/message/raw")).and_then(|r| r.as_str()).map_or(0, str::len)
}

/// `GM_API_LOG=path` logs every request (to find what uses up the API quota).
fn trace(what: &str) {
    if let Some(p) = std::env::var_os("GM_API_LOG") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), what.chars().take(160).collect::<String>());
        }
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Saving drafts of different sizes in real Gmail, the way it was done before (all of it in
    /// one JSON request) and as an upload. Every draft is deleted again.
    /// `GM_SIZES=<one of your signed-in addresses>` (and `GM_SIZES_MB=1,8,20`)
    #[test]
    #[ignore]
    fn sizes() {
        let Ok(email) = std::env::var("GM_SIZES") else { return };
        crate::config::follow_env();
        let api = Api::new(crate::config::load_client().expect("client"), auth::stored_refresh_token(&email).expect("token"));
        let sizes = std::env::var("GM_SIZES_MB").unwrap_or("1,3,5,8,15,24".into());
        for mb in sizes.split(',').filter_map(|x| x.trim().parse::<f64>().ok()) {
            let mut bytes = vec![0u8; (mb * 1024.0 * 1024.0) as usize];
            getrandom::fill(&mut bytes).unwrap();
            let info = crate::config::AccountInfo { email: email.clone(), ..Default::default() };
            let mut c = crate::compose::Compose::new(1, &info, "");
            c.subject = format!("gmail-rs size test {mb} MB");
            c.files.push(crate::mime::Part::new("random.bin", "application/octet-stream", bytes));
            let raw = crate::mime::build(&c.outgoing());
            let t = Instant::now();
            let json = api.post("drafts", &json!({ "message": { "raw": crate::mime::b64url(&raw) } }));
            eprintln!("{mb:>4} MB file, {:>5.1} MB mail: JSON   {:>6.1} s  {}", raw.len() as f64 / 1048576.0, t.elapsed().as_secs_f64(), json.as_ref().map(|_| "ok".to_string()).unwrap_or_else(|e| e.chars().take(140).collect()));
            if let Some(id) = json.ok().and_then(|v| v["id"].as_str().map(String::from)) {
                api.delete_draft(&id).unwrap();
            }
            let t = Instant::now();
            let up = api.save_draft(None, &raw, None, &|_| {});
            eprintln!("{:>32} upload {:>6.1} s  {}", "", t.elapsed().as_secs_f64(), up.as_ref().map(|_| "ok".to_string()).unwrap_or_else(|e| e.chars().take(140).collect()));
            if let Ok(d) = up {
                let t = Instant::now();
                let again = api.save_draft(Some(&d.id), &raw[..raw.len()], None, &|_| {});
                eprintln!("{:>32} again  {:>6.1} s  {}", "", t.elapsed().as_secs_f64(), again.as_ref().map(|x| format!("ok, same draft: {}", x.id == d.id)).unwrap_or_else(|e| e.chars().take(140).collect()));
                api.delete_draft(&d.id).unwrap();
            }
        }
    }
}
