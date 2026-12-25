//! A stand-in for Gmail's server (tests only): mail, drafts, labels, the mailbox's history,
//! searches, uploads and sending; what everything costs and how much of it goes in a "minute";
//! and trouble when it's asked for: connections that break before, during or after a request,
//! errors, slow answers and being offline. It behaves the way the real one was seen to.

use crate::mime::{b64url, param};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a minute is in tests.
pub const MINUTE: Duration = Duration::from_secs(2);

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Trouble {
    /// the connection breaks before anything is read
    Refuse,
    /// ... after this many bytes of the body arrived
    Break(usize),
    /// it's done, but the connection breaks before the answer
    NoAnswer,
    /// it's done, but the answer takes this long (ms)
    Late(u64),
    /// a slow connection: each 64 KB of the body take this long (ms)
    Slow(u64),
    Status(u16, &'static str),
}

#[derive(Clone, Debug, Default)]
pub struct Msg {
    pub id: String,
    pub thread: String,
    pub raw: Vec<u8>,
    pub labels: Vec<String>,
    pub date: i64,
    /// the last point of the history that's about it
    pub at: u64,
}

impl Msg {
    /// The message the way the app sees it.
    pub fn read(&self) -> crate::model::Message {
        crate::mime::message(&to_json(self))
    }

    pub fn has(&self, l: &str) -> bool {
        self.labels.iter().any(|x| x == l)
    }

    fn header(&self, k: &str) -> String {
        let raw = String::from_utf8_lossy(&self.raw).to_string();
        crate::mime::decode_words(get(&open(&raw).0, k))
    }

    fn subject(&self) -> String {
        self.header("subject")
    }
}

struct Session {
    draft: Option<String>,
    thread: Option<String>,
    total: usize,
    got: Vec<u8>,
    done: Option<Value>,
}

pub struct State {
    /// draft id -> its message
    pub drafts: BTreeMap<String, Msg>,
    /// everything that isn't a draft
    pub mail: Vec<Msg>,
    sessions: HashMap<String, Session>,
    /// the number of the next thing that gets an id
    pub next: u64,
    /// what was asked for, in order
    pub log: Vec<String>,
    /// for requests with this in them ("PUT /session"), once each and in order
    pub trouble: Vec<(&'static str, Trouble)>,
    pub offline: bool,
    /// the app's sign-in has ended
    pub signed_out: bool,
    /// how far this server's clock is ahead of the PC's (ms)
    pub ahead: i64,
    /// every answer takes this long
    pub lag: Duration,
    /// where the mailbox's history is, and what happened: (point, what)
    pub at: u64,
    history: Vec<(u64, Value)>,
    /// the history before this is forgotten
    pub oldest: u64,
    /// the user's own labels
    pub labels: Vec<Value>,
    pub filters: Vec<Value>,
    /// where mail can be forwarded to: the address, and whether it's confirmed
    pub forwards: Vec<(String, bool)>,
    pub vacation: Value,
    /// "Send mail as": the name on its mail
    pub sent_name: String,
    /// pictures on the web that mails show: "/name.png" and its bytes
    pub pictures: HashMap<String, Vec<u8>>,
    /// units used in the last minute, and all of them
    spent: Vec<(Instant, f64)>,
    pub used: f64,
    /// how many units there are in a minute
    pub limit: f64,
    /// requests refused for want of units
    pub refused: usize,
    /// whose mailbox it is
    pub me: String,
    /// its Google Calendar, and whether the app may use that
    pub events: Vec<Value>,
    pub no_calendar: bool,
    /// the events whose organizer Google Calendar told about an answer
    pub told: Vec<String>,
    /// Google's sign-in: what it gave out codes for (challenge, way back, permissions), and what
    /// was taken back
    codes: HashMap<String, (String, String, String)>,
    pub revoked: Vec<String>,
}

impl Default for State {
    fn default() -> State {
        State {
            drafts: Default::default(),
            mail: vec![],
            sessions: Default::default(),
            next: 0,
            log: vec![],
            trouble: vec![],
            offline: false,
            signed_out: false,
            ahead: 0,
            lag: Duration::ZERO,
            at: 1000,
            history: vec![],
            oldest: 0,
            labels: vec![],
            filters: vec![],
            forwards: vec![],
            vacation: json!({ "enableAutoReply": false }),
            sent_name: String::new(),
            pictures: HashMap::new(),
            spent: vec![],
            used: 0.0,
            limit: 6000.0,
            refused: 0,
            codes: Default::default(),
            revoked: vec![],
            me: "dana.levi@gmail.com".into(),
            events: vec![],
            no_calendar: false,
            told: vec![],
        }
    }
}

const SYSTEM: [&str; 13] = ["INBOX", "UNREAD", "STARRED", "IMPORTANT", "SENT", "DRAFT", "SPAM", "TRASH", "CATEGORY_PERSONAL", "CATEGORY_SOCIAL", "CATEGORY_PROMOTIONS", "CATEGORY_UPDATES", "CATEGORY_FORUMS"];

impl State {
    pub fn clock(&self) -> i64 {
        chrono::Utc::now().timestamp_millis() + self.ahead
    }

    fn id(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}{}", self.next)
    }

    pub fn sent(&self) -> Vec<&Msg> {
        self.mail.iter().filter(|m| m.has("SENT")).collect()
    }

    /// Someone else's mail that arrived (an hour ago).
    pub fn deliver(&mut self, raw: &str, thread: Option<&str>) -> Msg {
        let date = self.clock() - 3_600_000;
        self.put(raw, thread, &["INBOX"], date)
    }

    /// A message with these labels and date.
    pub fn put(&mut self, raw: &str, thread: Option<&str>, labels: &[&str], date: i64) -> Msg {
        // (a conversation has the id of its first message)
        let id = self.id("m");
        let m = Msg { thread: thread.map_or_else(|| id.clone(), String::from), id, raw: raw.as_bytes().to_vec(), labels: labels.iter().map(|l| l.to_string()).collect(), date, at: 0 };
        self.mail.push(m.clone());
        self.happened("messagesAdded", &m.id, &[]);
        m
    }

    /// A draft that's written on another device (`thread` empty: a new mail). Returns its message.
    pub fn draft(&mut self, raw: &str, thread: &str) -> String {
        let (id, msg) = (self.id("r"), self.id("m"));
        let thread = if thread.is_empty() { msg.as_str() } else { thread };
        let m = Msg { thread: thread.into(), id: msg.clone(), raw: raw.as_bytes().to_vec(), labels: vec!["DRAFT".into()], date: self.clock(), at: 0 };
        self.drafts.insert(id, m);
        self.happened("messagesAdded", &msg, &[]);
        msg
    }

    /// A simple mail from someone.
    pub fn mail_from(&mut self, from: &str, subject: &str, text: &str, thread: Option<&str>, labels: &[&str], minutes_ago: i64) -> Msg {
        let date = self.clock() - minutes_ago * 60_000;
        let (n, me) = (self.next, self.me.clone());
        self.put(&format!("From: {from}\r\nTo: Dana Levi <{me}>\r\nSubject: {subject}\r\nMessage-ID: <{n}@x.com>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}"), thread, labels, date)
    }

    /// A mail with looks.
    pub fn page(&mut self, from: &str, subject: &str, html: &str, labels: &[&str], minutes_ago: i64) -> Msg {
        let date = self.clock() - minutes_ago * 60_000;
        let (n, me) = (self.next, self.me.clone());
        self.put(&format!("From: {from}\r\nTo: Dana Levi <{me}>\r\nSubject: {subject}\r\nMessage-ID: <{n}@x.com>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}"), None, labels, date)
    }

    /// An event in the calendar: its id is its uid without what follows the "@".
    pub fn event(&mut self, uid: &str, title: &str, start: chrono::DateTime<chrono::Local>, minutes: i64, organizer: &str) {
        let me = self.me.clone();
        let id = uid.split('@').next().unwrap().to_string();
        self.events.push(json!({
            "id": id, "iCalUID": uid, "status": "confirmed", "summary": title, "htmlLink": format!("https://www.google.com/calendar/event?eid={id}"),
            "start": { "dateTime": start.to_rfc3339() }, "end": { "dateTime": (start + chrono::Duration::minutes(minutes)).to_rfc3339() },
            "organizer": { "email": organizer, "self": organizer == me },
            "attendees": [{ "email": organizer, "organizer": true, "responseStatus": "accepted" }, { "email": me, "self": true, "responseStatus": "needsAction" }],
        }));
    }

    /// What this account answered to an event in its calendar.
    pub fn answer_to(&self, uid: &str) -> String {
        let e = self.events.iter().rev().find(|e| e["iCalUID"] == uid);
        e.and_then(|e| e["attendees"].as_array()?.iter().find(|a| a["self"] == true)).map_or(String::new(), |a| a["responseStatus"].as_str().unwrap_or("").to_string())
    }

    /// A mail with files: (type, name, what's in it). A calendar file without a name is an
    /// invitation, next to the text and once more as a file, the way Google sends it.
    pub fn mail_with(&mut self, from: &str, subject: &str, files: &[(&str, &str, &[u8])], labels: &[&str], minutes_ago: i64) -> Msg {
        use base64::Engine;
        let date = self.clock() - minutes_ago * 60_000;
        let (n, me) = (self.next, self.me.clone());
        let code = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b).as_bytes().chunks(76).map(|l| String::from_utf8(l.to_vec()).unwrap()).collect::<Vec<_>>().join("\r\n");
        let mut text = format!("--alt\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPlease see {subject}.\r\n");
        let mut rest = String::new();
        for (mime, name, data) in files {
            if name.is_empty() {
                text += &format!("--alt\r\nContent-Type: {mime}; charset=\"UTF-8\"; method=REQUEST\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", code(data));
                rest += &format!("--mix\r\nContent-Type: application/ics; name=\"invite.ics\"\r\nContent-Disposition: attachment; filename=\"invite.ics\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", code(data));
            } else {
                rest += &format!("--mix\r\nContent-Type: {mime}; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", code(data));
            }
        }
        self.put(&format!("From: {from}\r\nTo: Dana Levi <{me}>\r\nSubject: {subject}\r\nMessage-ID: <{n}@x.com>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"mix\"\r\n\r\n--mix\r\nContent-Type: multipart/alternative; boundary=\"alt\"\r\n\r\n{text}--alt--\r\n\r\n{rest}--mix--"), None, labels, date)
    }

    fn all(&self) -> impl Iterator<Item = &Msg> {
        self.mail.iter().chain(self.drafts.values())
    }

    pub fn msg(&self, id: &str) -> Option<&Msg> {
        self.all().find(|m| m.id == id)
    }

    /// The messages of a conversation, oldest first.
    pub fn thread(&self, id: &str) -> Vec<&Msg> {
        let mut v: Vec<&Msg> = self.all().filter(|m| m.thread == id).collect();
        v.sort_by_key(|m| m.date);
        v
    }

    /// The labels of a conversation's messages, in short ("INBOX,UNREAD|SENT").
    pub fn labels_of(&self, thread: &str) -> String {
        self.thread(thread).iter().map(|m| {
            let mut l = m.labels.clone();
            l.sort();
            l.join(",")
        }).collect::<Vec<_>>().join("|")
    }

    /// Writes something into the history. (The conversation's own number is one further than the
    /// entry's: that's how Gmail does it.)
    fn happened(&mut self, what: &str, id: &str, changed: &[String]) {
        self.at += 2;
        let (n, at) = (self.at - 1, self.at);
        let Some(m) = self.mail.iter_mut().chain(self.drafts.values_mut()).find(|m| m.id == id) else { return };
        m.at = at;
        let mut one = json!({ "message": { "id": m.id, "threadId": m.thread, "labelIds": m.labels } });
        if !changed.is_empty() {
            one["labelIds"] = json!(changed);
        }
        self.history.push((n, json!({ "id": n.to_string(), "messages": [{ "id": id, "threadId": m.thread }], what: [one] })));
    }

    /// Changes a message's labels (somebody does, anywhere).
    pub fn relabel(&mut self, id: &str, add: &[&str], remove: &[&str]) {
        let Some(m) = self.mail.iter_mut().chain(self.drafts.values_mut()).find(|m| m.id == id) else { return };
        let added: Vec<String> = add.iter().filter(|l| !m.has(l)).map(|l| l.to_string()).collect();
        // (what goes to the trash or spam leaves the inbox)
        let out = if add.contains(&"TRASH") || add.contains(&"SPAM") { &["INBOX"][..] } else { &[] };
        let removed: Vec<String> = remove.iter().chain(out).filter(|l| m.has(l)).map(|l| l.to_string()).collect();
        m.labels.retain(|l| !removed.contains(l));
        m.labels.extend(added.iter().cloned());
        if !added.is_empty() {
            self.happened("labelsAdded", id, &added);
        }
        if !removed.is_empty() {
            self.happened("labelsRemoved", id, &removed);
        }
    }

    /// Deletes a message for good.
    pub fn delete(&mut self, id: &str) {
        self.happened("messagesDeleted", id, &[]);
        self.mail.retain(|m| m.id != id);
        self.drafts.retain(|_, m| m.id != id);
    }

    /// Whether a search finds a message, for as much of Gmail's search language as the app uses.
    fn search(&self, m: &Msg, q: &str) -> bool {
        // cut at the spaces that aren't in quotes or brackets; "OR" joins what's next to it
        let (mut words, mut now, mut quoted, mut depth) = (vec![], String::new(), false, 0);
        for c in q.chars().chain([' ']) {
            match c {
                '"' => quoted = !quoted,
                '(' | '{' => depth += 1,
                ')' | '}' => depth -= 1,
                _ => {}
            }
            if c == ' ' && !quoted && depth == 0 {
                words.push(std::mem::take(&mut now));
            } else {
                now.push(c);
            }
        }
        let mut all: Vec<Vec<String>> = vec![];
        let mut join = false;
        for w in words.into_iter().filter(|w| !w.is_empty()) {
            if w == "OR" {
                join = true;
            } else if std::mem::take(&mut join) && !all.is_empty() {
                all.last_mut().unwrap().push(w);
            } else {
                all.push(vec![w]);
            }
        }
        all.iter().all(|any| any.iter().any(|w| self.finds(m, w)))
    }

    /// ... one part of it.
    fn finds(&self, m: &Msg, w: &str) -> bool {
        if let Some(w) = w.strip_prefix('-') {
            return !self.finds(m, w);
        }
        if let Some(any) = w.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            return any.split(' ').any(|w| self.finds(m, w));
        }
        if let Some(all) = w.strip_prefix('(').and_then(|w| w.strip_suffix(')')) {
            return self.search(m, all);
        }
        let raw = String::from_utf8_lossy(&m.raw).to_lowercase();
        let Some((op, v)) = w.split_once(':') else {
            let w = w.trim_matches('"').to_lowercase();
            return raw.contains(&w) || m.subject().to_lowercase().contains(&w);
        };
        let v = v.trim_start_matches('(').trim_end_matches(')').to_lowercase();
        let header = |k: &str| {
            let h = m.header(k).to_lowercase();
            v.split(" or ").any(|v| v.split(' ').all(|x| h.contains(x.trim_matches('"'))))
        };
        let size = || {
            let (n, unit) = v.strip_suffix('m').map(|n| (n, 1 << 20)).or(v.strip_suffix('k').map(|n| (n, 1 << 10))).unwrap_or((&v, 1));
            n.parse::<usize>().unwrap_or_else(|_| panic!("no size: {w}")) * unit
        };
        let ago = || {
            let (n, unit) = v.split_at(v.len() - 1);
            let days = match unit {
                "d" => 1,
                "m" => 30,
                "y" => 365,
                _ => panic!("no time: {w}"),
            };
            self.clock() - n.parse::<i64>().unwrap() * days * 86_400_000
        };
        // (Gmail's API has midnight in California for days, which isn't what anyone wants)
        let second = || v.parse::<i64>().unwrap_or_else(|_| panic!("not the second a day begins: {w}")) * 1000;
        let label = || self.labels.iter().find(|l| l["name"].as_str().unwrap().to_lowercase().replace([' ', '/'], "-") == v).map(|l| l["id"].as_str().unwrap());
        match op {
            "in" | "is" | "label" => match v.as_str() {
                "anywhere" => true,
                "snoozed" | "scheduled" => false,
                "drafts" => m.has("DRAFT"),
                "read" => !m.has("UNREAD"),
                v => m.has(&v.to_uppercase()) || label().is_some_and(|l| m.has(l)),
            },
            "category" => m.has(&format!("CATEGORY_{}", v.to_uppercase().replace("PRIMARY", "PERSONAL"))),
            "from" if v == "me" => m.header("from").contains(&self.me),
            "from" | "to" | "cc" | "subject" => header(op),
            "has" => v == "attachment" && raw.contains("content-disposition: attachment"),
            "filename" => raw.contains(&format!(".{v}\"")) || v == "ics" && raw.contains("text/calendar"),
            "larger" => m.raw.len() > size(),
            "smaller" => m.raw.len() < size(),
            "newer_than" => m.date > ago(),
            "older_than" => m.date < ago(),
            "after" => m.date >= second(),
            "before" => m.date < second(),
            _ => raw.contains(&w.to_lowercase()),
        }
    }

    /// What a list request finds, newest first.
    fn listed(&self, q: &HashMap<String, Vec<String>>) -> Vec<&Msg> {
        let none = vec![];
        let labels = q.get("labelIds").unwrap_or(&none);
        let search = q.get("q").map_or("", |v| &v[0]);
        let away = q.contains_key("includeSpamTrash");
        let mut v: Vec<&Msg> = self.all().filter(|m| labels.iter().all(|l| m.has(l)) && (away || !m.has("TRASH") && !m.has("SPAM")) && self.search(m, search)).collect();
        v.sort_by_key(|m| (std::cmp::Reverse(m.date), m.id.clone()));
        v
    }

    fn label(&self, id: &str) -> Option<Value> {
        let mut l = if SYSTEM.contains(&id) { json!({ "id": id, "name": id, "type": "system" }) } else { self.labels.iter().find(|l| l["id"] == id)?.clone() };
        let of: Vec<&Msg> = self.all().filter(|m| m.has(id) && (id == "TRASH" || id == "SPAM" || !m.has("TRASH") && !m.has("SPAM"))).collect();
        let threads = |f: &dyn Fn(&&&Msg) -> bool| {
            let mut t: Vec<&str> = of.iter().filter(f).map(|m| m.thread.as_str()).collect();
            t.sort();
            t.dedup();
            t.len()
        };
        l["messagesTotal"] = json!(of.len());
        l["threadsTotal"] = json!(threads(&|_| true));
        l["threadsUnread"] = json!(threads(&|m| m.has("UNREAD")));
        Some(l)
    }

    /// Whether there are units left for a request (at the prices the real one has).
    fn pay(&mut self, method: &str, path: &str) -> bool {
        let units = crate::api::cost(method, path);
        let now = Instant::now();
        // (a hair less than a minute: the requests' way here isn't always the same)
        self.spent.retain(|x| now.duration_since(x.0) < MINUTE.mul_f32(0.97));
        if self.spent.iter().map(|x| x.1).sum::<f64>() + units > self.limit {
            self.refused += 1;
            return false;
        }
        self.spent.push((now, units));
        self.used += units;
        true
    }
}

pub struct Fake {
    pub url: String,
    state: Arc<Mutex<State>>,
}

impl Fake {
    pub fn start() -> Fake {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let state: Arc<Mutex<State>> = Default::default();
        let (s, u) = (state.clone(), url.clone());
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (s, u) = (s.clone(), u.clone());
                std::thread::spawn(move || {
                    let _ = serve(c, &s, &u);
                });
            }
        });
        Fake { url, state }
    }

    pub fn now(&self) -> MutexGuard<'_, State> {
        let start = Instant::now();
        loop {
            match self.state.try_lock() {
                Ok(g) => return g,
                Err(std::sync::TryLockError::Poisoned(e)) => panic!("the stand-in broke: {e}"),
                Err(_) => assert!(start.elapsed() < Duration::from_secs(5), "now() twice in one expression?"),
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn api(&self) -> crate::api::Api {
        crate::api::Api::on(&self.url, MINUTE)
    }

    /// The browser on Google's sign-in page `url`: everything there is allowed but what has this
    /// in its name ("all": it's refused). Returns what the page says that comes back.
    pub fn browser(&self, url: &str, but: &str) -> String {
        let q = query(url.split_once('?').expect("Google's page").1);
        let get = |k: &str| q.get(k).map_or("", |v| v[0].as_str());
        let mut back = format!("{}/?state={}", get("redirect_uri"), crate::auth::enc(get("state")));
        if but == "all" {
            back += "&error=access_denied";
        } else {
            let scope = get("scope").split(' ').filter(|s| but.is_empty() || !s.contains(but)).collect::<Vec<_>>().join(" ");
            let mut s = self.now();
            let code = format!("4/{}", s.id("code"));
            back += &format!("&code={}&scope={}", crate::auth::enc(&code), crate::auth::enc(&scope));
            s.codes.insert(code, (get("code_challenge").into(), get("redirect_uri").into(), scope));
        }
        crate::auth::agent().get(back).call().unwrap().body_mut().read_to_string().unwrap()
    }

    /// Orders trouble.
    pub fn trouble(&self, on: &'static str, what: &[Trouble]) {
        self.now().trouble.extend(what.iter().map(|t| (on, t.clone())));
    }

    /// How often something was asked for since the log was emptied.
    pub fn asked(&self, what: &str) -> usize {
        self.now().log.iter().filter(|l| l.contains(what)).count()
    }
}

/// With `GM_JITTER=<ms>` every answer takes a different time, up to that long on the way there and
/// up to that long back, like on the real internet: what's said may be old when it arrives, and
/// answers overtake each other.
fn jitter() {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let ms = *MS.get_or_init(|| std::env::var("GM_JITTER").ok().and_then(|s| s.parse().ok()).unwrap_or(0));
    if ms > 0 {
        use std::hash::{BuildHasher, Hasher};
        std::thread::sleep(Duration::from_millis(std::hash::RandomState::new().build_hasher().finish() % ms));
    }
}

fn serve(c: TcpStream, state: &Mutex<State>, url: &str) -> std::io::Result<()> {
    let mut out = c.try_clone()?;
    let mut r = BufReader::new(c);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let mut words = line.split_whitespace();
        let (method, path) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("").to_string());
        let mut headers: HashMap<String, String> = HashMap::new();
        loop {
            let mut h = String::new();
            r.read_line(&mut h)?;
            match h.trim_end().split_once(':') {
                Some((k, v)) => headers.insert(k.to_ascii_lowercase(), v.trim().to_string()),
                None => break,
            };
        }
        let what = format!("{method} {path}");
        let (trouble, lag) = {
            let mut s = state.lock().unwrap();
            s.log.push(what.clone());
            if s.offline {
                return Ok(());
            }
            (s.trouble.iter().position(|t| what.contains(t.0)).map(|p| s.trouble.remove(p).1), s.lag)
        };
        if trouble == Some(Trouble::Refuse) {
            return Ok(());
        }
        let len: usize = headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
        let mut body = vec![0; if let Some(Trouble::Break(n)) = trouble { n.min(len) } else { len }];
        if let Some(Trouble::Slow(ms)) = trouble {
            for part in body.chunks_mut(64 * 1024) {
                r.read_exact(part)?;
                std::thread::sleep(Duration::from_millis(ms));
            }
        } else {
            r.read_exact(&mut body)?;
        }
        if let Some(Trouble::Break(_)) = trouble {
            // Google keeps what arrived, in steps of 256 KB
            let whole = body.len() / (256 * 1024) * (256 * 1024);
            body.truncate(whole);
            if path.starts_with("/session/") {
                if let Some(s) = state.lock().unwrap().sessions.get_mut(path.trim_start_matches("/session/")) {
                    s.got.extend(body);
                }
            }
            return Ok(());
        }
        std::thread::sleep(lag);
        jitter();
        let mut kind = "application/json".to_string();
        let trouble = trouble.or_else(|| (state.lock().unwrap().signed_out && !path.contains("googleapis.com/")).then_some(Trouble::Status(401, "Request had invalid authentication credentials.")));
        let (status, extra, text) = match trouble {
            Some(Trouble::Status(n, m)) => (n, String::new(), json!({ "error": { "code": n, "message": m } }).to_string()),
            _ if path == "/batch/gmail/v1" => {
                kind = "multipart/mixed; boundary=batch_answer".into();
                batch(&mut state.lock().unwrap(), &String::from_utf8_lossy(&body), url)
            }
            _ => answer(&mut state.lock().unwrap(), &method, &path, &headers, body, url),
        };
        if trouble == Some(Trouble::NoAnswer) {
            return Ok(());
        }
        if let Some(Trouble::Late(ms)) = trouble {
            std::thread::sleep(Duration::from_millis(ms));
        }
        jitter();
        let date = chrono::DateTime::from_timestamp_millis(state.lock().unwrap().clock()).unwrap().format("%a, %d %b %Y %H:%M:%S GMT");
        let picture = state.lock().unwrap().pictures.get(path.split('?').next().unwrap()).filter(|_| status == 200).cloned();
        if let Some(b) = picture {
            write!(out, "HTTP/1.1 200 X\r\nDate: {date}\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\r\n", b.len())?;
            out.write_all(&b)?;
            out.flush()?;
            continue;
        }
        write!(out, "HTTP/1.1 {status} X\r\nDate: {date}\r\nContent-Type: {kind}\r\n{extra}Content-Length: {}\r\n\r\n{text}", text.len())?;
        out.flush()?;
    }
}

/// Several requests in one.
fn batch(s: &mut State, body: &str, url: &str) -> (u16, String, String) {
    let mut out = String::new();
    for part in body.split("--batch_gmailrs").filter(|p| p.contains("Content-ID:")) {
        let id = part.split("<item").nth(1).unwrap().split('>').next().unwrap();
        let line = part.lines().find(|l| l.starts_with("GET ")).unwrap();
        let path = line.trim_start_matches("GET ").trim();
        s.log.push(format!("  GET {path}"));
        let (status, _, text) = answer(s, "GET", path, &HashMap::new(), vec![], url);
        out += &format!("--batch_answer\r\nContent-Type: application/http\r\nContent-ID: <response-item{id}>\r\n\r\nHTTP/1.1 {status} X\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{text}\r\n");
    }
    (200, String::new(), out + "--batch_answer--\r\n")
}

/// The part of a URL behind the "?".
fn query(q: &str) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for kv in q.split('&').filter(|x| !x.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let mut bytes = vec![];
        let mut b = v.bytes();
        while let Some(c) = b.next() {
            match c {
                b'%' => {
                    let hex: String = [b.next().unwrap(), b.next().unwrap()].iter().map(|c| *c as char).collect();
                    bytes.push(u8::from_str_radix(&hex, 16).unwrap());
                }
                b'+' => bytes.push(b' '),
                c => bytes.push(c),
            }
        }
        out.entry(k.into()).or_default().push(String::from_utf8(bytes).unwrap());
    }
    out
}

/// Google's part in signing in.
fn google(s: &mut State, p: &str, form: &HashMap<String, Vec<String>>) -> (u16, String, String) {
    let get = |k: &str| form.get(k).map_or(String::new(), |v| v[0].clone());
    let ok = |v: Value| (200, String::new(), v.to_string());
    let no = || (400, String::new(), json!({ "error": "invalid_grant", "error_description": "Bad Request" }).to_string());
    match p {
        "token" if get("grant_type") == "authorization_code" => {
            // (a code is good once, and only for the one who asked for it)
            let Some((challenge, back, scope)) = s.codes.remove(&get("code")) else { return no() };
            use base64::Engine;
            let print = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(<sha2::Sha256 as sha2::Digest>::digest(get("code_verifier").as_bytes()));
            if print != challenge || back != get("redirect_uri") || get("client_id").is_empty() || get("client_secret").is_empty() {
                return no();
            }
            s.signed_out = false;
            let n = s.id("t");
            ok(json!({ "access_token": format!("access-{n}"), "expires_in": 3599, "refresh_token": format!("refresh-{n}"), "scope": scope, "token_type": "Bearer" }))
        }
        "token" if s.signed_out || !get("refresh_token").starts_with("refresh-") => no(),
        "token" => ok(json!({ "access_token": "access-again", "expires_in": 3599, "token_type": "Bearer" })),
        "revoke" => {
            s.revoked.push(get("token"));
            ok(json!({}))
        }
        "v1/userinfo" => ok(json!({ "sub": "1", "email": s.me, "email_verified": true, "name": "Dana Levi" })),
        _ => (404, String::new(), String::new()),
    }
}

fn answer(s: &mut State, method: &str, path: &str, headers: &HashMap<String, String>, body: Vec<u8>, url: &str) -> (u16, String, String) {
    let bad = |n: u16, m: &str| (n, String::new(), json!({ "error": { "code": n, "message": m } }).to_string());
    let gone = || bad(404, "Requested entity was not found.");
    let ok = |v: Value| (200, String::new(), v.to_string());
    let done = || (204, String::new(), String::new());
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if let Some((_, p)) = path.split_once("googleapis.com/") {
        return google(s, p, &query(&String::from_utf8_lossy(&body)));
    }
    if let Some(sid) = path.strip_prefix("/session/") {
        let Some(x) = s.sessions.get_mut(sid) else { return gone() };
        if x.done.is_none() {
            let range = headers.get("content-range").map(|r| r.trim_start_matches("bytes ").to_string()).unwrap_or_default();
            if let Some(from) = range.split('-').next().and_then(|n| n.parse::<usize>().ok()) {
                assert_eq!(from, x.got.len(), "goes on where it stopped");
                x.got.extend(&body);
            }
            if x.got.len() < x.total {
                let got = if x.got.is_empty() { String::new() } else { format!("Range: bytes=0-{}\r\n", x.got.len() - 1) };
                return (308, got, String::new());
            }
            // (without a conversation named it's in a new one, also a draft that's saved again)
            let (raw, draft, thread) = (std::mem::take(&mut x.got), x.draft.clone(), x.thread.clone());
            let msg = s.id("m");
            let id = draft.unwrap_or_else(|| s.id("r"));
            let m = Msg { thread: thread.unwrap_or_else(|| msg.clone()), id: msg.clone(), raw, labels: vec!["DRAFT".into()], date: s.clock(), at: 0 };
            let done = json!({ "id": id, "message": { "id": m.id, "threadId": m.thread, "labelIds": ["DRAFT"] } });
            // (saved again it's a new message, and the old one is gone)
            if let Some(old) = s.drafts.get(&id).map(|m| m.id.clone()) {
                s.happened("messagesDeleted", &old, &[]);
            }
            s.drafts.insert(id, m);
            s.happened("messagesAdded", &msg, &[]);
            s.sessions.get_mut(sid).unwrap().done = Some(done);
        }
        return ok(s.sessions[sid].done.clone().unwrap());
    }
    if let Some(p) = path.strip_prefix("/calendar/v3/calendars/primary/events") {
        return calendar(s, method, p, v);
    }
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let upload = p.starts_with("/upload/");
    let Some(p) = p.strip_prefix("/upload").unwrap_or(p).strip_prefix("/gmail/v1/users/me/") else { return ok(json!({})) };
    if !s.pay(method, &path[path.find("users/me/").unwrap() + 9..]) {
        let m = "Quota exceeded for quota metric 'Total Query Cost' and limit 'Units per minute per user' of service 'gmail.googleapis.com' for consumer 'project_number:1'.";
        return (403, String::new(), json!({ "error": { "code": 403, "message": m, "errors": [{ "message": m, "domain": "usageLimits", "reason": "rateLimitExceeded" }], "status": "PERMISSION_DENIED" } }).to_string());
    }
    if upload {
        let draft = p.strip_prefix("drafts/").map(String::from);
        if draft.as_ref().is_some_and(|d| !s.drafts.contains_key(d)) {
            return gone();
        }
        let sid = s.id("s");
        let total = headers.get("x-upload-content-length").and_then(|n| n.parse().ok()).unwrap_or(0);
        s.sessions.insert(sid.clone(), Session { draft, thread: v.pointer("/message/threadId").and_then(|t| t.as_str()).map(String::from), total, got: vec![], done: None });
        return (200, format!("Location: {url}/session/{sid}\r\n"), String::new());
    }
    let q = query(q);
    let format = q.get("format").map_or("full", |v| &v[0]).to_string();
    let list = |k: &str| -> Vec<String> { v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect() };
    let parts: Vec<&str> = p.split('/').collect();
    let max: usize = q.get("maxResults").and_then(|v| v[0].parse().ok()).unwrap_or(100);
    let from: usize = q.get("pageToken").and_then(|v| v[0].trim_start_matches('p').parse().ok()).unwrap_or(0);
    let relabel = |s: &mut State, ids: Vec<String>, add: &[String], remove: &[String]| {
        let (a, r): (Vec<&str>, Vec<&str>) = (add.iter().map(|x| x.as_str()).collect(), remove.iter().map(|x| x.as_str()).collect());
        ids.iter().for_each(|id| s.relabel(id, &a, &r));
    };
    let of_thread = |s: &State, id: &str| -> Vec<String> { s.thread(id).iter().map(|m| m.id.clone()).collect() };
    match (method, &parts[..]) {
        ("POST", ["drafts", "send"]) => {
            let Some(m) = s.drafts.get(v["id"].as_str().unwrap_or("")).cloned() else { return gone() };
            let read = m.read();
            if read.to.is_empty() && read.cc.is_empty() && read.bcc.is_empty() {
                return bad(400, "Recipient address required");
            }
            s.happened("messagesDeleted", &m.id, &[]);
            s.drafts.remove(v["id"].as_str().unwrap_or(""));
            let id = s.id("m");
            // (what's sent to oneself is in the inbox as well)
            let mine = m.read().to.iter().any(|a| a.email == s.me);
            let labels: Vec<String> = if mine { vec!["UNREAD".into(), "SENT".into(), "INBOX".into()] } else { vec!["SENT".into()] };
            // (it only gets a name that others know it by now)
            let raw = if read.message_id.is_empty() { [format!("Message-ID: <{id}@mail.gmail.com>\r\n").as_bytes(), &m.raw].concat() } else { m.raw };
            let m = Msg { id: id.clone(), raw, labels: labels.clone(), date: s.clock(), thread: m.thread, at: m.at };
            let done = json!({ "id": id, "threadId": m.thread, "labelIds": labels });
            s.mail.push(m);
            s.happened("messagesAdded", &id, &[]);
            ok(done)
        }
        // (one that's in the trash isn't listed, but it can still be asked for)
        ("GET", ["drafts"]) => ok(json!({ "drafts": s.drafts.iter().filter(|d| !d.1.has("TRASH")).map(|(id, m)| json!({ "id": id, "message": { "id": m.id, "threadId": m.thread } })).collect::<Vec<_>>() })),
        ("GET", ["drafts", id]) => match s.drafts.get(*id) {
            Some(m) => ok(json!({ "id": id, "message": { "id": m.id, "threadId": m.thread, "labelIds": m.labels } })),
            None => gone(),
        },
        ("DELETE", ["drafts", id]) => {
            let Some(m) = s.drafts.get(*id).map(|m| m.id.clone()) else { return gone() };
            s.delete(&m);
            done()
        }
        ("GET", ["threads"]) => {
            let found = s.listed(&q);
            let mut ids: Vec<&str> = vec![];
            for m in &found {
                if !ids.contains(&m.thread.as_str()) {
                    ids.push(&m.thread);
                }
            }
            let page: Vec<Value> = ids.iter().skip(from).take(max).map(|t| json!({ "id": t, "snippet": "", "historyId": s.thread(t).iter().map(|m| m.at).max().unwrap_or(0).to_string() })).collect();
            let mut a = json!({ "threads": page, "resultSizeEstimate": ids.len().min(201) });
            if ids.len() > from + max {
                a["nextPageToken"] = json!(format!("p{}", from + max));
            }
            ok(a)
        }
        ("GET", ["messages"]) => {
            let found = s.listed(&q);
            let page: Vec<Value> = found.iter().skip(from).take(max).map(|m| json!({ "id": m.id, "threadId": m.thread })).collect();
            let mut a = json!({ "messages": page, "resultSizeEstimate": found.len().min(201) });
            if found.len() > from + max {
                a["nextPageToken"] = json!(format!("p{}", from + max));
            }
            ok(a)
        }
        ("GET", ["threads", id]) => {
            let all = s.thread(id);
            if all.is_empty() {
                return gone();
            }
            ok(json!({ "id": id, "historyId": all.iter().map(|m| m.at).max().unwrap_or(0).to_string(), "messages": all.into_iter().map(|m| shape(m, &format)).collect::<Vec<_>>() }))
        }
        ("GET", ["messages", id]) => match s.msg(id) {
            Some(m) => ok(shape(m, &format)),
            None => gone(),
        },
        ("GET", ["messages", id, "attachments", att]) => {
            let Some(m) = s.msg(id) else { return gone() };
            match attachment(&m.raw, att) {
                Some(d) => ok(json!({ "size": d.len(), "data": b64url(&d) })),
                None => gone(),
            }
        }
        ("POST", ["threads", id, what @ ("modify" | "trash" | "untrash")]) => {
            let ids = of_thread(s, id);
            if ids.is_empty() {
                return gone();
            }
            match *what {
                "modify" => relabel(s, ids, &list("addLabelIds"), &list("removeLabelIds")),
                "trash" => relabel(s, ids, &["TRASH".into()], &[]),
                _ => relabel(s, ids, &[], &["TRASH".into()]),
            }
            ok(json!({ "id": id }))
        }
        ("DELETE", ["threads", id]) => {
            of_thread(s, id).iter().for_each(|m| s.delete(m));
            done()
        }
        ("POST", ["messages", "batchModify"]) => {
            relabel(s, list("ids"), &list("addLabelIds"), &list("removeLabelIds"));
            done()
        }
        ("POST", ["messages", "batchDelete"]) => {
            list("ids").iter().for_each(|m| s.delete(m));
            done()
        }
        ("POST", ["messages", id, what @ ("modify" | "trash" | "untrash")]) => {
            if s.msg(id).is_none() {
                return gone();
            }
            let ids = vec![id.to_string()];
            match *what {
                "modify" => relabel(s, ids, &list("addLabelIds"), &list("removeLabelIds")),
                "trash" => relabel(s, ids, &["TRASH".into()], &[]),
                _ => relabel(s, ids, &[], &["TRASH".into()]),
            }
            ok(json!({ "id": id }))
        }
        ("GET", ["labels"]) => {
            let mut all: Vec<Value> = SYSTEM.iter().map(|l| json!({ "id": l, "name": l, "type": "system" })).collect();
            all.extend(s.labels.iter().cloned());
            ok(json!({ "labels": all }))
        }
        ("GET", ["labels", id]) => match s.label(id) {
            Some(l) => ok(l),
            None => gone(),
        },
        ("POST", ["labels"]) => {
            if s.labels.iter().any(|l| l["name"] == v["name"]) {
                return bad(409, "Label name exists or conflicts");
            }
            let mut l = v.clone();
            l["id"] = json!(s.id("Label_n"));
            l["type"] = json!("user");
            s.labels.push(l.clone());
            ok(l)
        }
        ("PATCH", ["labels", id]) => {
            let Some(l) = s.labels.iter_mut().find(|l| l["id"] == **id) else { return gone() };
            for (k, x) in v.as_object().into_iter().flatten() {
                l[k] = x.clone();
            }
            ok(l.clone())
        }
        ("DELETE", ["labels", id]) => {
            let n = s.labels.len();
            s.labels.retain(|l| l["id"] != **id);
            if s.labels.len() == n {
                return gone();
            }
            let has: Vec<String> = s.all().filter(|m| m.has(id)).map(|m| m.id.clone()).collect();
            relabel(s, has, &[], &[id.to_string()]);
            done()
        }
        ("GET", ["history"]) => {
            let start: u64 = q["startHistoryId"][0].parse().unwrap();
            if start < s.oldest {
                return gone();
            }
            let new: Vec<&Value> = s.history.iter().filter(|h| h.0 > start).map(|h| &h.1).collect();
            // (three at a time, to have several pages)
            let mut a = json!({ "historyId": s.at.to_string() });
            if !new.is_empty() {
                a["history"] = json!(new.iter().skip(from).take(max.min(40)).collect::<Vec<_>>());
            }
            if new.len() > from + 40 {
                a["nextPageToken"] = json!(format!("p{}", from + 40));
            }
            ok(a)
        }
        ("GET", ["profile"]) => {
            let mut t: Vec<&str> = s.all().filter(|m| !m.has("TRASH") && !m.has("SPAM")).map(|m| m.thread.as_str()).collect();
            let messages = t.len();
            t.sort();
            t.dedup();
            ok(json!({ "emailAddress": s.me, "historyId": s.at.to_string(), "messagesTotal": messages, "threadsTotal": t.len() }))
        }
        ("GET", ["settings", "filters"]) => ok(json!({ "filter": s.filters })),
        ("GET", ["settings", "forwardingAddresses"]) => ok(json!({ "forwardingAddresses": s.forwards.iter().map(|(a, ok)| json!({ "forwardingEmail": a, "verificationStatus": if *ok { "accepted" } else { "pending" } })).collect::<Vec<_>>() })),
        ("POST", ["settings", "filters"]) => {
            let mut f = v.clone();
            f["id"] = json!(s.id("f"));
            s.filters.push(f.clone());
            ok(f)
        }
        ("DELETE", ["settings", "filters", id]) => {
            s.filters.retain(|f| f["id"] != **id);
            done()
        }
        ("GET", ["settings", "sendAs"]) => {
            let other = json!({ "sendAsEmail": "shop@x.com", "displayName": "The shop", "replyToAddress": "", "signature": "", "isPrimary": false, "isDefault": false, "treatAsAlias": true, "verificationStatus": "accepted" });
            ok(json!({ "sendAs": [other, { "sendAsEmail": s.me, "displayName": s.sent_name, "replyToAddress": "", "signature": "", "isPrimary": true, "isDefault": true }] }))
        }
        ("PATCH", ["settings", "sendAs", who]) => {
            if String::from_utf8_lossy(&crate::mime::percent_decode(who)) != s.me.as_str() {
                return gone();
            }
            s.sent_name = v["displayName"].as_str().unwrap_or("").to_string();
            ok(json!({ "sendAsEmail": s.me, "displayName": s.sent_name, "isPrimary": true, "isDefault": true }))
        }
        ("GET", ["settings", "vacation"]) => ok(s.vacation.clone()),
        ("PUT", ["settings", "vacation"]) => {
            s.vacation = v.clone();
            ok(v)
        }
        _ => bad(404, "no such method"),
    }
}

/// Google Calendar, as much of it as the app uses.
fn calendar(s: &mut State, method: &str, path: &str, v: Value) -> (u16, String, String) {
    let ok = |v: Value| (200, String::new(), v.to_string());
    let bad = |n: u16, m: &str, why: &str| (n, String::new(), json!({ "error": { "code": n, "message": m, "errors": [{ "message": m, "domain": "global", "reason": why }] } }).to_string());
    if s.no_calendar {
        let m = "Request had insufficient authentication scopes.";
        return (403, String::new(), json!({ "error": { "code": 403, "message": m, "errors": [{ "message": "Insufficient Permission", "domain": "global", "reason": "insufficientPermissions" }], "status": "PERMISSION_DENIED", "details": [{ "@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT" }] } }).to_string());
    }
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let q = query(q);
    let get = |k: &str| q.get(k).map(|v| v[0].clone());
    let time = |v: &Value| v["dateTime"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
    let parts: Vec<&str> = p.split('/').skip(1).collect();
    let me = s.me.clone();
    let marked = |mut e: Value| {
        for a in e["attendees"].as_array_mut().into_iter().flatten() {
            if a["email"] == me.as_str() {
                a["self"] = json!(true);
            }
        }
        e
    };
    match (method, &parts[..]) {
        ("GET", []) => {
            let found: Vec<Value> = if let Some(uid) = get("iCalUID") {
                s.events.iter().filter(|e| e["iCalUID"] == uid.as_str()).cloned().collect()
            } else {
                let at = |k: &str| chrono::DateTime::parse_from_rfc3339(&get(k).unwrap()).unwrap();
                let (from, to) = (at("timeMin"), at("timeMax"));
                let mut v: Vec<Value> = s.events.iter().filter(|e| time(&e["start"]).is_some_and(|t| t < to) && time(&e["end"]).is_some_and(|t| t > from)).cloned().collect();
                v.sort_by_key(|e| time(&e["start"]));
                v
            };
            ok(json!({ "items": found }))
        }
        ("GET", [id, "instances"]) => {
            let Some(mut e) = s.events.iter().find(|e| e["id"] == *id).cloned() else { return bad(404, "Not Found", "notFound") };
            let start = get("originalStart").unwrap();
            let t = chrono::DateTime::parse_from_rfc3339(&start).unwrap().to_utc();
            e["id"] = json!(format!("{id}_{}", t.format("%Y%m%dT%H%M%SZ")));
            e["recurringEventId"] = json!(id);
            e["originalStartTime"] = json!({ "dateTime": start });
            e["start"] = json!({ "dateTime": start });
            e.as_object_mut().unwrap().remove("recurrence");
            ok(json!({ "items": [e] }))
        }
        ("POST", ["import"]) => {
            if v["iCalUID"].as_str().is_none_or(|u| u.is_empty()) || time(&v["start"]).is_none() {
                return bad(400, "Missing iCalUID or start time.", "required");
            }
            let mut e = marked(v);
            e["id"] = json!(s.id("e"));
            e["htmlLink"] = json!("https://www.google.com/calendar/event?eid=new");
            s.events.push(e.clone());
            ok(e)
        }
        ("PATCH", [id]) => {
            let base = id.split('_').next().unwrap().to_string();
            // (one day of a series, changed: it gets an entry of its own)
            if !s.events.iter().any(|e| e["id"] == *id) {
                let Some(mut e) = s.events.iter().find(|e| e["id"] == base.as_str()).cloned() else { return bad(404, "Not Found", "notFound") };
                e["id"] = json!(id);
                e["recurringEventId"] = json!(base);
                e.as_object_mut().unwrap().remove("recurrence");
                s.events.push(e);
            }
            if get("sendUpdates").as_deref() == Some("all") {
                s.told.push(id.to_string());
            }
            let e = s.events.iter_mut().find(|e| e["id"] == *id).unwrap();
            for (k, x) in v.as_object().into_iter().flatten() {
                e[k] = x.clone();
            }
            *e = marked(e.clone());
            ok(e.clone())
        }
        _ => bad(404, "Not Found", "notFound"),
    }
}

/// A message as Gmail's JSON, with as much of it as was asked for.
fn shape(m: &Msg, format: &str) -> Value {
    let mut v = to_json(m);
    match format {
        "full" => {}
        "raw" => {
            v["raw"] = json!(b64url(&m.raw));
            v.as_object_mut().unwrap().remove("payload");
        }
        "metadata" => {
            let p = v["payload"].as_object_mut().unwrap();
            p.remove("parts");
            p.remove("body");
        }
        _ => {
            v.as_object_mut().unwrap().remove("payload");
        }
    }
    v
}

/// A message (RFC 5322) as Gmail's JSON.
pub fn to_json(m: &Msg) -> Value {
    let raw = std::str::from_utf8(&m.raw).unwrap();
    let mut v = json!({ "id": m.id, "threadId": m.thread, "labelIds": m.labels, "internalDate": m.date.to_string(), "historyId": m.at.to_string(), "snippet": "", "sizeEstimate": m.raw.len(), "payload": part(raw, "0") });
    v["snippet"] = json!(snippet(&crate::mime::message(&v)));
    v
}

/// The start of what a message says, on one line and as HTML, as Gmail has it.
fn snippet(m: &crate::model::Message) -> String {
    let text = m.text.clone().unwrap_or_else(|| {
        let html = m.html.clone().unwrap_or_default();
        html.split('<').enumerate().map(|(i, p)| if i == 0 { p } else { p.split_once('>').map_or("", |x| x.1) }).collect::<Vec<_>>().join(" ")
    });
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
    line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// One part: (headers, unfolded; what's under them).
fn open(raw: &str) -> (Vec<(String, String)>, &str) {
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw, ""));
    let mut h: Vec<(String, String)> = vec![];
    for l in head.split("\r\n") {
        assert!(l.len() <= 998, "line too long");
        if l.starts_with([' ', '\t']) {
            h.last_mut().unwrap().1.push_str(l);
        } else if let Some((k, v)) = l.split_once(':') {
            h.push((k.to_string(), v.trim().to_string()));
        }
    }
    (h, body)
}

fn get<'a>(h: &'a [(String, String)], k: &str) -> &'a str {
    h.iter().find(|x| x.0.eq_ignore_ascii_case(k)).map_or("", |x| &x.1)
}

fn kids<'a>(h: &[(String, String)], body: &'a str) -> Vec<&'a str> {
    let b = format!("--{}", param(get(h, "content-type"), "boundary"));
    let inside = body.split(&format!("{b}--")).next().unwrap();
    inside.split(&format!("{b}\r\n")).skip(1).map(|p| p.strip_suffix("\r\n").unwrap_or(p)).collect()
}

fn decoded(h: &[(String, String)], body: &str) -> Vec<u8> {
    use base64::Engine;
    match get(h, "content-transfer-encoding").to_ascii_lowercase().as_str() {
        "base64" => base64::engine::general_purpose::STANDARD.decode(body.replace("\r\n", "")).unwrap(),
        "quoted-printable" => crate::mime::qp_decode(body, true),
        _ => body.as_bytes().to_vec(),
    }
}

fn part(raw: &str, at: &str) -> Value {
    let (h, body) = open(raw);
    let ct = get(&h, "content-type");
    let mime = ct.split(';').next().unwrap().trim().to_ascii_lowercase();
    let mime = if mime.is_empty() { "text/plain".to_string() } else { mime };
    let headers: Vec<Value> = h.iter().map(|(k, v)| json!({ "name": k, "value": v })).collect();
    if mime.starts_with("multipart/") {
        let parts: Vec<Value> = kids(&h, body).iter().enumerate().map(|(i, p)| part(p, &format!("{at}.{i}"))).collect();
        return json!({ "mimeType": mime, "filename": "", "headers": headers, "body": { "size": 0 }, "parts": parts });
    }
    let data = decoded(&h, body);
    let mut name = param(get(&h, "content-disposition"), "filename");
    if name.is_empty() {
        name = param(ct, "name");
    }
    // a mail in the mail is a file, and Gmail tells what's in it, too
    if mime == "message/rfc822" {
        let inner = part(std::str::from_utf8(&data).unwrap(), &format!("{at}.0"));
        return json!({ "mimeType": mime, "filename": name, "headers": headers, "body": { "size": data.len(), "attachmentId": at }, "parts": [inner] });
    }
    // (Gmail gives these a name, and never their text)
    if name.is_empty() && mime == "text/calendar" {
        name = "invite.ics".into();
    }
    let body = if name.is_empty() { json!({ "size": data.len(), "data": b64url(&data) }) } else { json!({ "size": data.len(), "attachmentId": at }) };
    json!({ "mimeType": mime, "filename": name, "headers": headers, "body": body })
}

/// The bytes of the part at "0.1.2".
pub fn attachment(raw: &[u8], at: &str) -> Option<Vec<u8>> {
    let mut p = std::str::from_utf8(raw).ok()?.to_string();
    for i in at.split('.').skip(1) {
        let (h, body) = open(&p);
        p = match get(&h, "content-type").starts_with("message/rfc822") {
            true => String::from_utf8(decoded(&h, body)).ok()?,
            false => kids(&h, body).into_iter().nth(i.parse().ok()?)?.to_string(),
        };
    }
    let (h, body) = open(&p);
    Some(decoded(&h, body))
}
