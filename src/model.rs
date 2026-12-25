//! What the app knows about mail: labels, conversation summaries (the list) and full
//! conversations (the reading view).

use chrono::{DateTime, Datelike, Local, TimeZone};
use serde::{Deserialize, Serialize};

pub const INBOX: &str = "INBOX";
pub const UNREAD: &str = "UNREAD";
pub const STARRED: &str = "STARRED";
pub const IMPORTANT: &str = "IMPORTANT";
pub const SENT: &str = "SENT";
pub const DRAFT: &str = "DRAFT";
pub const SPAM: &str = "SPAM";
pub const TRASH: &str = "TRASH";
pub const CAT_PERSONAL: &str = "CATEGORY_PERSONAL";
pub const CAT_SOCIAL: &str = "CATEGORY_SOCIAL";
pub const CAT_PROMOTIONS: &str = "CATEGORY_PROMOTIONS";
pub const CAT_UPDATES: &str = "CATEGORY_UPDATES";
pub const CAT_FORUMS: &str = "CATEGORY_FORUMS";
/// Gmail's Snoozed and Scheduled folders: searches (in:snoozed, in:scheduled), not labels
pub const SNOOZED: &str = "SNOOZED";
pub const SCHEDULED: &str = "SCHEDULED";

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub system: bool,
    #[serde(default)]
    pub threads_unread: u32,
    #[serde(default)]
    pub threads_total: u32,
    #[serde(default)]
    pub messages_total: u32,
    /// (background, text) as #rrggbb, for user labels with a color
    #[serde(default)]
    pub color: Option<(String, String)>,
    /// labelShow, labelHide or labelShowIfUnread
    #[serde(default)]
    pub list_visibility: String,
    /// it isn't shown on the rows of the message list
    #[serde(default)]
    pub not_on_rows: bool,
}

/// What's changed about a label.
#[derive(Clone, Debug)]
pub enum LabelEdit {
    /// with those it's in ("Work/Clients")
    Name(String),
    /// background and text
    Color(String, String),
    /// labelShow, labelHide or labelShowIfUnread
    Show(String),
    OnRows(bool),
}

/// ... as how deep each of them is, and its own name there.
pub fn label_depths(names: &[&str]) -> Vec<(usize, String)> {
    let tree = label_tree(names);
    tree.iter().map(|(over, own)| (std::iter::successors(*over, |p| tree[*p].0).take(20).count(), own.clone())).collect()
}

/// The label a label is in, and what's left of its own name there (see [`label_tree`]).
pub fn label_parent(labels: &[Label], name: &str) -> (Option<String>, String) {
    let names: Vec<&str> = labels.iter().filter(|l| !l.system).map(|l| l.name.as_str()).chain([name]).collect();
    let (over, own) = label_tree(&names).pop().unwrap_or_default();
    (over.map(|k| names[k].to_string()), own)
}

/// Labels in their order: those in a label come right after it.
pub fn label_order(name: &str) -> Vec<String> {
    name.to_lowercase().split('/').map(|s| s.trim().to_string()).collect()
}

/// For each of these label names (in their order) the one it's in, and what's left of its own
/// name there: "Trips/Rome" is "Rome" in "Trips", if there is a "Trips".
pub fn label_tree(names: &[&str]) -> Vec<(Option<usize>, String)> {
    let low: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    names.iter().map(|n| {
        n.rmatch_indices('/').find_map(|(k, _)| {
            let over = n[..k].to_lowercase();
            low.iter().position(|l| *l == over).map(|p| (Some(p), n[k + 1..].to_string()))
        }).unwrap_or_else(|| (None, n.to_string()))
    }).collect()
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct MsgMeta {
    pub id: String,
    pub from_name: String,
    pub from_email: String,
    pub to: String,
    /// milliseconds since 1970 (Gmail's internalDate)
    pub date: i64,
    pub labels: Vec<String>,
    /// its header looks like there are files in it (see clips.rs)
    #[serde(default)]
    pub file: bool,
    /// the start of its text
    #[serde(default)]
    pub snippet: String,
}

impl MsgMeta {
    pub fn unread(&self) -> bool {
        self.labels.iter().any(|l| l == UNREAD)
    }
}

/// What the mailbox's history says about one message.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// it came in, with these labels
    Added(Vec<String>),
    Gone,
    /// its labels are now these
    Labels(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// its place in the history
    pub at: u64,
    pub msg: String,
    pub what: What,
}

/// A message in a conversation's row, or in the conversation itself.
pub trait InThread {
    fn id(&self) -> &str;
    fn labels_mut(&mut self) -> &mut Vec<String>;
}

impl InThread for MsgMeta {
    fn id(&self) -> &str {
        &self.id
    }
    fn labels_mut(&mut self) -> &mut Vec<String> {
        &mut self.labels
    }
}

impl InThread for Message {
    fn id(&self) -> &str {
        &self.id
    }
    fn labels_mut(&mut self) -> &mut Vec<String> {
        &mut self.labels
    }
}

/// Follows a conversation from `start` to `end` of the mailbox's history, where `what` happened
/// to it. `right` is the point up to which it's known to be as Gmail has it. `Ok`: it's right up
/// to `end` now; `Err`: these messages are missing in it (none: too much was missed before).
pub fn follow<M: InThread>(right: &mut u64, messages: &mut Vec<M>, start: u64, end: u64, what: &[Change]) -> Result<(), Vec<String>> {
    let mut missing: Vec<String> = vec![];
    for c in what.iter().filter(|c| c.at > *right) {
        let at = messages.iter().position(|m| m.id() == c.msg);
        match (&c.what, at) {
            (What::Gone, Some(k)) => {
                messages.remove(k);
            }
            (What::Gone, None) => missing.retain(|m| *m != c.msg),
            (What::Added(l) | What::Labels(l), Some(k)) => *messages[k].labels_mut() = l.clone(),
            (What::Added(_) | What::Labels(_), None) if missing.contains(&c.msg) => {}
            (What::Added(_) | What::Labels(_), None) => missing.push(c.msg.clone()),
        }
    }
    if *right < start {
        return Err(vec![]);
    }
    if !missing.is_empty() {
        return Err(missing);
    }
    *right = end.max(*right);
    Ok(())
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct ThreadSummary {
    pub id: String,
    /// up to this point of the mailbox's history the row is as Gmail has it
    pub history_id: u64,
    pub snippet: String,
    pub subject: String,
    pub messages: Vec<MsgMeta>,
    pub attachment: bool,
}

impl ThreadSummary {
    /// The row without the messages that are in the trash, or in the trash (`bin`) with only
    /// those, as in Gmail. None: that's all of them.
    pub fn partly(&self, bin: bool) -> Option<ThreadSummary> {
        let messages: Vec<MsgMeta> = self.messages.iter().filter(|m| m.labels.iter().any(|l| l == TRASH) == bin).cloned().collect();
        if messages.is_empty() || messages.len() == self.messages.len() {
            return None;
        }
        let snippet = messages.iter().rev().map(|m| &m.snippet).find(|s| !s.is_empty()).unwrap_or(&self.snippet).clone();
        Some(ThreadSummary { id: self.id.clone(), history_id: self.history_id, snippet, subject: self.subject.clone(), attachment: messages.iter().any(|m| m.file), messages })
    }
    pub fn has(&self, label: &str) -> bool {
        self.messages.iter().any(|m| m.labels.iter().any(|l| l == label))
    }
    pub fn unread(&self) -> bool {
        self.has(UNREAD)
    }
    pub fn starred(&self) -> bool {
        self.has(STARRED)
    }
    pub fn important(&self) -> bool {
        self.has(IMPORTANT)
    }
    pub fn date(&self) -> i64 {
        // like Gmail: the newest message that isn't a draft
        self.messages.iter().filter(|m| !m.labels.iter().any(|l| l == DRAFT)).map(|m| m.date).max().or_else(|| self.messages.iter().map(|m| m.date).max()).unwrap_or(0)
    }
    pub fn labels(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for m in &self.messages {
            for l in &m.labels {
                if !v.contains(l) {
                    v.push(l.clone());
                }
            }
        }
        v
    }
    pub fn add_label(&mut self, l: &str) {
        for m in &mut self.messages {
            if !m.labels.iter().any(|x| x == l) {
                m.labels.push(l.to_string());
            }
        }
    }
    pub fn remove_label(&mut self, l: &str) {
        for m in &mut self.messages {
            m.labels.retain(|x| x != l);
        }
    }
    /// "Dana, me (3)" as in Gmail's list: who took part, unread senders in bold.
    /// Returns the parts as (name, unread), how many messages there are (a draft counts, as in
    /// Gmail), and whether one is a draft.
    pub fn senders(&self, me: &str) -> (Vec<(String, bool)>, usize, bool) {
        let mut out: Vec<(String, bool)> = vec![];
        let mut draft = false;
        let msgs: Vec<&MsgMeta> = self.messages.iter().filter(|m| {
            let d = m.labels.iter().any(|l| l == DRAFT);
            draft |= d;
            !d
        }).collect();
        let n = if msgs.is_empty() { 0 } else { self.messages.len() };
        let name_of = |m: &MsgMeta| -> String {
            if m.from_email.eq_ignore_ascii_case(me) {
                "me".to_string()
            } else if n > 1 {
                short_name(&m.from_name, &m.from_email)
            } else if m.from_name.is_empty() {
                m.from_email.clone()
            } else {
                m.from_name.clone()
            }
        };
        // first sender, then the last two distinct ones (Gmail shows up to three)
        let mut picks: Vec<&MsgMeta> = vec![];
        if let Some(f) = msgs.first() {
            picks.push(f);
        }
        for m in msgs.iter().rev().take(2).collect::<Vec<_>>().into_iter().rev() {
            if !picks.iter().any(|p| p.id == m.id) {
                picks.push(m);
            }
        }
        for m in picks {
            let name = name_of(m);
            let unread = m.unread();
            if let Some(e) = out.iter_mut().find(|(x, _)| *x == name) {
                e.1 |= unread;
            } else {
                out.push((name, unread));
            }
        }
        (out, n, draft)
    }
}

/// First name only, for lists of several people ("Dana Levi" -> "Dana").
pub fn short_name(name: &str, email: &str) -> String {
    let n = name.trim();
    if n.is_empty() {
        return email.split('@').next().unwrap_or(email).to_string();
    }
    if n.contains('@') {
        return n.split('@').next().unwrap_or(n).to_string();
    }
    n.split_whitespace().next().unwrap_or(n).trim_matches(|c| c == '"' || c == ',').to_string()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub filename: String,
    pub mime: String,
    pub size: u64,
    /// `Content-ID` without the angle brackets, for `cid:` pictures in the HTML.
    pub content_id: Option<String>,
    pub inline: bool,
    /// small parts come with their bytes
    #[serde(skip)]
    pub data: Option<Vec<u8>>,
    #[serde(default)]
    pub charset: String,
}

impl Attachment {
    /// An event, or an invitation to one.
    pub fn is_calendar(&self) -> bool {
        self.mime.eq_ignore_ascii_case("text/calendar") || self.mime.eq_ignore_ascii_case("application/ics") || self.filename.to_lowercase().ends_with(".ics")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub name: String,
    pub email: String,
}

impl Address {
    pub fn display(&self) -> String {
        if self.name.is_empty() { self.email.clone() } else { self.name.clone() }
    }

    pub fn is(&self, email: &str) -> bool {
        self.email.eq_ignore_ascii_case(email)
    }

    /// Whether Gmail takes it: something@something.tld (tried out: it has no use for "x.y" or
    /// "my_host.com")
    pub fn valid(&self) -> bool {
        let Some((user, host)) = self.email.rsplit_once('@') else { return false };
        let quoted = user.len() > 2 && user.starts_with('"') && user.ends_with('"');
        let user_ok = !user.is_empty() && (quoted || !user.contains(|c: char| c.is_whitespace() || c.is_control() || "()<>[]:;@\\,\"".contains(c)));
        let host_ok = host.split('.').count() > 1 && host.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
        let tld = host.rsplit('.').next().unwrap_or("");
        user_ok && host_ok && tld.chars().count() > 1 && !tld.chars().all(|c| c.is_ascii_digit())
    }

    /// The address as mail has to write it: a domain in other letters goes as "xn--…".
    pub fn ascii(&self) -> String {
        match self.email.rsplit_once('@') {
            Some((user, host)) if !host.is_ascii() => {
                let labels: Vec<String> = host.split('.').map(|l| if l.is_ascii() { l.to_string() } else { format!("xn--{}", punycode(&l.to_lowercase())) }).collect();
                format!("{user}@{}", labels.join("."))
            }
            _ => self.email.clone(),
        }
    }

    /// For reading: Dana Levi <dana@x.com>
    pub fn full(&self) -> String {
        if self.name.is_empty() {
            self.email.clone()
        } else {
            format!("{} <{}>", self.name, self.email)
        }
    }

    /// The same so that it can be read back: names with commas and the like in quotes.
    pub fn typed(&self) -> String {
        if self.name.is_empty() {
            return self.email.clone();
        }
        format!("{} <{}>", quoted(&self.name), self.email)
    }
}

/// RFC 3492.
fn punycode(label: &str) -> String {
    let digit = |d: u32| (if d < 26 { b'a' + d as u8 } else { b'0' + (d - 26) as u8 }) as char;
    let all: Vec<u32> = label.chars().map(|c| c as u32).collect();
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let basic = out.len() as u32;
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut done) = (128u32, 0u32, 72u32, basic);
    while let Some(&m) = all.iter().filter(|c| **c >= n).min() {
        delta += (m - n) * (done + 1);
        n = m;
        for &c in &all {
            if c < n {
                delta += 1;
            }
            if c != n {
                continue;
            }
            let (mut q, mut k) = (delta, 36);
            loop {
                let t = if k <= bias { 1 } else { (k - bias).min(26) };
                if q < t {
                    break;
                }
                out.push(digit(t + (q - t) % (36 - t)));
                q = (q - t) / (36 - t);
                k += 36;
            }
            out.push(digit(q));
            delta /= if done == basic { 700 } else { 2 };
            delta += delta / (done + 1);
            k = 0;
            while delta > 455 {
                delta /= 35;
                k += 36;
            }
            bias = k + 36 * delta / (delta + 38);
            delta = 0;
            done += 1;
        }
        delta += 1;
        n += 1;
    }
    out
}

/// A name as mail headers want it: in quotes if it has any of their special characters.
pub fn quoted(name: &str) -> String {
    if name.chars().all(|c| c.is_alphanumeric() || c.is_whitespace() || "!#$%&'*+-/=?^_`{|}~".contains(c) || !c.is_ascii() && !c.is_control()) && name.trim() == name {
        return name.to_string();
    }
    let mut s = String::from("\"");
    for c in name.chars() {
        if c == '"' || c == '\\' {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s
}

#[derive(Clone, Debug, Default)]
pub struct Message {
    pub id: String,
    pub thread_id: String,
    pub labels: Vec<String>,
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub subject: String,
    pub date: i64,
    pub snippet: String,
    pub message_id: String,
    pub references: String,
    pub html: Option<String>,
    pub text: Option<String>,
    pub attachments: Vec<Attachment>,
    pub unsubscribe: Option<String>,
    /// List-Unsubscribe's mail address, and whether its web link takes a one-click POST (RFC 8058)
    pub unsub_mailto: Option<String>,
    pub one_click: bool,
    pub mailed_by: String,
    /// whose signature it has, one that Gmail found to be good
    pub signed_by: String,
    /// whether it was encrypted on its way to Gmail, as far as that's known
    pub encrypted: Option<bool>,
    /// an emoji reaction (Gmail's text/vnd.google.email-reaction+json part) to the message
    /// whose Message-ID is `in_reply_to`
    pub reaction: Option<String>,
    pub in_reply_to: String,
    /// the text of its calendar file, for an invitation (see ics.rs)
    pub calendar: Option<String>,
}

impl Message {
    pub fn has(&self, l: &str) -> bool {
        self.labels.iter().any(|x| x == l)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Thread {
    pub id: String,
    pub subject: String,
    pub messages: Vec<Message>,
    /// up to this point of the mailbox's history it's as Gmail has it
    pub history_id: u64,
    /// ... except for these messages, which aren't here
    pub lacks: Vec<String>,
    /// as it's shown: how many messages are left out (see [`Thread::away`])
    pub hidden: usize,
}

impl Thread {
    /// Whether a message isn't shown with the others: deleted ones (and discarded drafts) are
    /// only shown in the trash (`bin`), and there only they are.
    pub fn away(&self, bin: bool) -> impl Fn(&Message) -> bool + use<> {
        let some = self.messages.iter().any(|m| m.has(TRASH) == bin);
        move |m| some && m.has(TRASH) != bin
    }

    pub fn labels(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for m in &self.messages {
            for l in &m.labels {
                if !v.contains(l) {
                    v.push(l.clone());
                }
            }
        }
        v
    }
}

pub fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now)
}

/// Date as the list shows it: the time today, "Mar 4" this year, "3/4/23" before that.
pub fn list_date(ms: i64) -> String {
    let d = local(ms);
    let now = Local::now();
    if d.date_naive() == now.date_naive() {
        d.format("%-I:%M %p").to_string()
    } else if d.year() == now.year() {
        d.format("%b %-d").to_string()
    } else {
        d.format("%-m/%-d/%y").to_string()
    }
}

/// The date in an open message's header, as in Gmail: "5:09 PM (27 minutes ago)", "Tue, Dec 22,
/// 5:09 PM (2 days ago)" for two weeks, then without how long ago it was.
pub fn long_date(ms: i64) -> String {
    let (d, now) = (local(ms), Local::now());
    let ago = now.signed_duration_since(d);
    let n = |n: i64, what: &str| format!("({n} {what}{} ago)", if n == 1 { "" } else { "s" });
    let time = d.format("%-I:%M %p");
    let day = if d.year() == now.year() { d.format("%a, %b %-d") } else { d.format("%b %-d, %Y") };
    let today = d.date_naive() == now.date_naive();
    if ago.num_minutes() < -1 {
        // ahead: a scheduled message
        return if today { time.to_string() } else { format!("{day}, {time}") };
    }
    let rel = match () {
        _ if ago.num_minutes() < 60 => n(ago.num_minutes().max(0), "minute"),
        _ if ago.num_hours() < 24 => n(ago.num_hours(), "hour"),
        // (by the calendar: yesterday morning isn't "1 day" and yesterday evening "0 days")
        _ => n((now.date_naive() - d.date_naive()).num_days(), "day"),
    };
    if today {
        format!("{time} {rel}")
    } else if ago.num_days() < 14 {
        format!("{day}, {time} {rel}")
    } else {
        format!("{day}, {time}")
    }
}

pub fn human_size(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{} KB", n / 1024)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

/// Names Gmail shows for its system labels.
pub fn system_name(id: &str) -> Option<&'static str> {
    Some(match id {
        INBOX => "Inbox",
        STARRED => "Starred",
        IMPORTANT => "Important",
        SENT => "Sent",
        DRAFT => "Drafts",
        SPAM => "Spam",
        TRASH => "Trash",
        UNREAD => "Unread",
        CAT_PERSONAL => "Primary",
        CAT_SOCIAL => "Social",
        CAT_PROMOTIONS => "Promotions",
        CAT_UPDATES => "Updates",
        CAT_FORUMS => "Forums",
        "CHAT" => "Chats",
        SCHEDULED => "Scheduled",
        SNOOZED => "Snoozed",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn following_the_history() {
        let m = |id: &str, l: &[&str]| MsgMeta { id: id.into(), labels: l.iter().map(|x| x.to_string()).collect(), ..Default::default() };
        let c = |at: u64, msg: &str, what: What| Change { at, msg: msg.into(), what };
        let l = |l: &[&str]| What::Labels(l.iter().map(|x| x.to_string()).collect());
        // read on the phone, then starred
        let (mut right, mut v) = (100, vec![m("a", &["INBOX", "UNREAD"])]);
        assert_eq!(follow(&mut right, &mut v, 90, 120, &[c(105, "a", l(&["INBOX"])), c(110, "a", l(&["INBOX", "STARRED"]))]), Ok(()));
        assert_eq!((right, &v[0].labels[..]), (120, &["INBOX".to_string(), "STARRED".into()][..]));
        // something from before the row was fetched: it's in it already
        let (mut right, mut v) = (100, vec![m("a", &["INBOX"])]);
        assert_eq!(follow(&mut right, &mut v, 90, 95, &[c(92, "a", l(&["INBOX", "UNREAD"]))]), Ok(()));
        assert_eq!((right, v[0].labels.len()), (100, 1));
        // a draft saved twice, then sent: only what's left counts
        let (mut right, mut v) = (100, vec![m("a", &["INBOX"])]);
        let what = [c(101, "d1", What::Added(vec!["DRAFT".into()])), c(102, "d1", What::Gone), c(103, "d2", What::Added(vec!["DRAFT".into()])), c(104, "d2", What::Gone), c(105, "s", What::Added(vec!["SENT".into()])), c(106, "s", l(&["SENT", "INBOX"]))];
        assert_eq!(follow(&mut right, &mut v, 90, 110, &what), Err(vec!["s".into()]));
        assert_eq!(right, 100, "it isn't right yet");
        // ... and once that one is there as well, nothing is missing
        v.push(m("s", &["SENT"]));
        assert_eq!(follow(&mut right, &mut v, 90, 110, &what), Ok(()));
        assert_eq!((right, &v[1].labels[..]), (110, &["SENT".to_string(), "INBOX".into()][..]));
        // a message deleted for good
        assert_eq!(follow(&mut right, &mut v, 110, 111, &[c(111, "a", What::Gone)]), Ok(()));
        assert_eq!(v.len(), 1);
        // a stretch in between is missing
        let (mut right, mut v) = (100, vec![m("a", &["INBOX", "UNREAD"])]);
        assert_eq!(follow(&mut right, &mut v, 200, 210, &[c(205, "a", l(&["INBOX"]))]), Err(vec![]));
        assert_eq!((right, v[0].labels.len()), (100, 1), "changed as far as it's known, but not taken for right");
    }

    #[test]
    fn what_gmail_takes_for_an_address() {
        // (each of these was tried on Gmail)
        let ok = |e: &str| Address { name: String::new(), email: e.into() }.valid();
        for e in ["a@b.co", "a..b@x.com", "a+b@x.com", "a'b@x.com", "a!#$%*/=?^_`{|}~b@x.com", "\"a b\"@x.com", "דנה@x.com", "a@sub.x-y.co.il", "dana@דוגמה.com"] {
            assert!(ok(e), "{e}");
        }
        for e in ["", "a", "a@b.c", "a@x_y.com", "a@localhost", "a@x..com", "a@x.com.", "a b@x.com", "a@b@x.com", "@x.com"] {
            assert!(!ok(e), "{e}");
        }
    }

    #[test]
    fn foreign_domains() {
        let a = |e: &str| Address { name: String::new(), email: e.into() }.ascii();
        assert_eq!(a("dana@דוגמה.com"), "dana@xn--6dbbec0c.com");
        assert_eq!(a("x@münchen.de"), "x@xn--mnchen-3ya.de");
        assert_eq!(a("x@例え.jp"), "x@xn--r8jz45g.jp");
        assert_eq!(a("x@дом.рф"), "x@xn--d1aqf.xn--p1ai");
        assert_eq!(a("x@plain.com"), "x@plain.com");
    }
}
