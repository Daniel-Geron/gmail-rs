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
}

impl MsgMeta {
    pub fn unread(&self) -> bool {
        self.labels.iter().any(|l| l == UNREAD)
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct ThreadSummary {
    pub id: String,
    pub history_id: u64,
    pub snippet: String,
    pub subject: String,
    pub messages: Vec<MsgMeta>,
    pub attachment: bool,
}

impl ThreadSummary {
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
    /// Returns the parts as (name, unread) plus the message count.
    pub fn senders(&self, me: &str) -> (Vec<(String, bool)>, usize, bool) {
        let mut out: Vec<(String, bool)> = vec![];
        let mut draft = false;
        let msgs: Vec<&MsgMeta> = self.messages.iter().filter(|m| {
            let d = m.labels.iter().any(|l| l == DRAFT);
            draft |= d;
            !d
        }).collect();
        let n = msgs.len();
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
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Address {
    pub name: String,
    pub email: String,
}

impl Address {
    pub fn display(&self) -> String {
        if self.name.is_empty() { self.email.clone() } else { self.name.clone() }
    }
    pub fn full(&self) -> String {
        if self.name.is_empty() {
            self.email.clone()
        } else {
            format!("{} <{}>", self.name, self.email)
        }
    }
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
}

impl Thread {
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

/// "Mon, Mar 4, 10:32 AM (2 days ago)" as in the open message's header.
pub fn long_date(ms: i64) -> String {
    let d = local(ms);
    let now = Local::now();
    let ago = now.signed_duration_since(d);
    let rel = if ago.num_minutes() < 1 {
        "now".to_string()
    } else if ago.num_minutes() < 60 {
        let m = ago.num_minutes();
        format!("{m} minute{} ago", if m == 1 { "" } else { "s" })
    } else if ago.num_hours() < 24 {
        let h = ago.num_hours();
        format!("{h} hour{} ago", if h == 1 { "" } else { "s" })
    } else if ago.num_days() < 30 {
        let n = ago.num_days();
        format!("{n} day{} ago", if n == 1 { "" } else { "s" })
    } else {
        String::new()
    };
    let base = if d.year() == now.year() { d.format("%a, %b %-d, %-I:%M %p").to_string() } else { d.format("%a, %b %-d, %Y, %-I:%M %p").to_string() };
    if rel.is_empty() { base } else { format!("{base} ({rel})") }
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
        "SCHEDULED" => "Scheduled",
        _ => return None,
    })
}
