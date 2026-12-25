//! What Gmail keeps on its own servers but its API can't set: snoozed conversations, mail
//! scheduled to go later, muted conversations and blocked senders. They're kept in
//! `%APPDATA%\gmail-rs\local.json` and carried out by the background notifier (notify.rs), so
//! they happen while this PC is on (or as soon as it is again). Message templates live here too.

use crate::api::{Api, DraftRef, is_temporary};
use crate::disk::{self, Found};
use crate::model::{INBOX, SENT, SPAM, UNREAD};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Snooze {
    pub acct: String,
    pub thread: String,
    /// when it comes back (unix seconds)
    pub until: i64,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Scheduled {
    pub acct: String,
    /// the Gmail draft that is sent
    pub draft: String,
    #[serde(default)]
    pub thread: String,
    /// when it goes (unix seconds)
    pub at: i64,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub to: String,
    /// the start of the text, for the list
    #[serde(default)]
    pub snippet: String,
    /// why the last try failed; it's tried again a minute later
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub retry_at: i64,
    /// Gmail was asked to send it, and what came of it isn't known yet
    #[serde(default)]
    pub asked: bool,
    /// when its draft was saved, by Gmail's clock (unix ms)
    #[serde(default)]
    pub saved: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Template {
    pub name: String,
    #[serde(default)]
    pub subject: String,
    /// the text, with its bold, links and lists (they come back when it's inserted)
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub rich: crate::rich::Rich,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Local {
    #[serde(default)]
    pub snoozed: Vec<Snooze>,
    #[serde(default)]
    pub scheduled: Vec<Scheduled>,
    /// (account, conversation)
    #[serde(default)]
    pub muted: Vec<(String, String)>,
    /// (account, address in lower case)
    #[serde(default)]
    pub blocked: Vec<(String, String)>,
    #[serde(default)]
    pub templates: Vec<Template>,
    /// invitations answered here: (account, event, answer)
    #[serde(default)]
    pub answers: Vec<(String, String, crate::ics::Answer)>,
}

impl Local {
    pub fn snooze_of(&self, acct: &str, thread: &str) -> Option<&Snooze> {
        self.snoozed.iter().find(|s| s.acct == acct && s.thread == thread)
    }

    pub fn scheduled_in(&self, acct: &str, thread: &str) -> Option<&Scheduled> {
        // a new mail whose conversation isn't known yet goes by its draft
        self.scheduled.iter().find(|s| s.acct == acct && (s.thread == thread || s.thread.is_empty() && s.draft == thread))
    }

    pub fn is_muted(&self, acct: &str, thread: &str) -> bool {
        self.muted.iter().any(|(a, t)| a == acct && t == thread)
    }

    pub fn is_blocked(&self, acct: &str, email: &str) -> bool {
        self.blocked.iter().any(|(a, e)| a == acct && e.eq_ignore_ascii_case(email))
    }

    /// Whether the notifier has anything to look after for this account (it runs for it then,
    /// even with its notifications off).
    pub fn needs_watch(&self, acct: &str) -> bool {
        self.snoozed.iter().any(|s| s.acct == acct) || self.scheduled.iter().any(|s| s.acct == acct) || self.muted.iter().any(|m| m.0 == acct) || self.blocked.iter().any(|b| b.0 == acct)
    }
}

fn path() -> PathBuf {
    crate::config::data_dir().join("local.json")
}

/// When the file last changed (the window reads it again then).
pub fn stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

/// What this process last saw in the file, for when it can't be read for a moment.
static LAST: Mutex<Option<Local>> = Mutex::new(None);

/// What's in the file, and whether that's known at all.
fn read(path: &Path, last: &Mutex<Option<Local>>) -> (Local, bool) {
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    let l = match disk::load::<Local>(path) {
        Found::There(l) => l,
        Found::Nothing => Local::default(),
        Found::Unreadable => return (last.clone().unwrap_or_default(), last.is_some()),
    };
    *last = Some(l.clone());
    (l, true)
}

pub fn load() -> Local {
    read(&path(), &LAST).0
}

/// False if the file is there, but can't be read, and never could.
pub fn known() -> bool {
    read(&path(), &LAST).1
}

/// Changes the file. The window and the notifier both write it, so only one at a time does,
/// reading it again first.
pub fn update<R>(f: impl FnOnce(&mut Local) -> R) -> R {
    try_update(f).0
}

/// ... and says if that didn't work.
pub fn try_update<R>(f: impl FnOnce(&mut Local) -> R) -> (R, Result<(), String>) {
    update_in(&path(), &LAST, f)
}

fn update_in<R>(path: &Path, last: &Mutex<Option<Local>>, f: impl FnOnce(&mut Local) -> R) -> (R, Result<(), String>) {
    let _one = disk::lock(&path.with_extension("lock"));
    let (mut l, known) = read(path, last);
    let r = f(&mut l);
    if !known {
        // (it isn't replaced by something that knows nothing of what's in it)
        return (r, Err("local.json can't be read right now".into()));
    }
    let done = serde_json::to_vec_pretty(&l).map_err(|e| e.to_string()).and_then(|b| disk::keep(path, &b).map_err(|e| e.to_string()));
    if done.is_ok() {
        *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(l);
    }
    (r, done)
}

/// What [`run_due`] did, for the notification.
pub enum Done {
    /// a snoozed conversation is back in the inbox
    Back { thread: String, subject: String, from: String },
    /// scheduled mail went out
    Sent { thread: String, subject: String, to: String },
    /// scheduled mail couldn't go and won't be tried again
    Failed { subject: String, error: String },
}

/// Carries out what's due for one account: snoozed mail comes back to the inbox as unread, and
/// scheduled mail is sent.
pub fn run_due(api: &Api, acct: &str, l: &Local) -> Vec<Done> {
    let now = chrono::Utc::now().timestamp();
    let snoozes: Vec<Snooze> = l.snoozed.iter().filter(|s| s.acct == acct && s.until <= now).cloned().collect();
    let sends: Vec<Scheduled> = l.scheduled.iter().filter(|s| s.acct == acct && s.at <= now && s.retry_at <= now).cloned().collect();
    let mut out = vec![];
    for s in snoozes {
        match api.modify_threads(std::slice::from_ref(&s.thread), &[INBOX, UNREAD], &[]) {
            Ok(()) => {
                update(|l| l.snoozed.retain(|x| x != &s));
                out.push(Done::Back { thread: s.thread, subject: s.subject, from: s.from });
            }
            // deleted for good meanwhile
            Err(e) if e.starts_with("404") => update(|l| l.snoozed.retain(|x| x != &s)),
            Err(_) => {} // offline: next time
        }
    }
    for m in sends {
        let is = |x: &Scheduled| x.acct == m.acct && x.draft == m.draft;
        let off = |l: &mut Local| l.scheduled.retain(|x| !is(x));
        // written down before it's asked for: if the answer is lost on the way (or the PC goes
        // off just then), it won't go twice
        let asked = update(|l| {
            l.scheduled.iter_mut().find(|x| is(x)).map(|x| {
                x.error.clear();
                std::mem::replace(&mut x.asked, true)
            })
        });
        let Some(asked) = asked else { continue }; // cancelled a moment ago
        let d = DraftRef { id: m.draft.clone(), msg: String::new(), thread: m.thread.clone(), at: if m.saved > 0 { m.saved } else { m.at * 1000 } };
        match crate::outbox::send_scheduled(api, &d, asked) {
            Ok(Some(s)) => {
                update(off);
                out.push(Done::Sent { thread: if s.thread.is_empty() { m.thread.clone() } else { s.thread }, subject: m.subject.clone(), to: m.to.clone() });
            }
            // the draft was deleted somewhere: there's nothing to send
            Ok(None) => update(off),
            Err(e) if is_temporary(&e) || crate::outbox::signed_out(&e) => {
                // another try in a minute
                update(|l| {
                    if let Some(x) = l.scheduled.iter_mut().find(|x| is(x)) {
                        (x.error, x.retry_at) = (e, now + 60);
                    }
                });
            }
            Err(e) => {
                update(off);
                out.push(Done::Failed { subject: m.subject.clone(), error: e });
            }
        }
    }
    out
}

/// What to do with a message that just arrived: (to spam, out of the inbox).
pub fn rule_for(l: &Local, acct: &str, thread: &str, from: &str, labels: &[String]) -> (bool, bool) {
    if labels.iter().any(|x| x == SENT) {
        return (false, false);
    }
    if l.is_blocked(acct, from) && !labels.iter().any(|x| x == SPAM) {
        return (true, false);
    }
    (false, l.is_muted(acct, thread) && labels.iter().any(|x| x == INBOX))
}

/// Applies [`rule_for`] to a message. Returns true when it was moved (no notification then).
pub fn apply_rule(api: &Api, l: &Local, acct: &str, msg: &str, thread: &str, from: &str, labels: &[String]) -> bool {
    match rule_for(l, acct, thread, from, labels) {
        (true, _) => api.modify_message(msg, &[SPAM], &[INBOX]).is_ok(),
        (false, true) => api.modify_message(msg, &[], &[INBOX]).is_ok(),
        _ => false,
    }
}

/// Snooze and schedule times like Gmail's menus offer them. `now` is local time.
pub mod when {
    use chrono::{Datelike, Duration, Local, NaiveTime, TimeZone, Weekday};

    fn at(day: chrono::NaiveDate, h: u32, m: u32) -> chrono::DateTime<Local> {
        let t = day.and_time(NaiveTime::from_hms_opt(h, m, 0).unwrap());
        Local.from_local_datetime(&t).earliest().unwrap_or_else(|| Local.from_utc_datetime(&t))
    }

    fn next(day: chrono::NaiveDate, wd: Weekday) -> chrono::NaiveDate {
        let mut d = day + Duration::days(1);
        while d.weekday() != wd {
            d += Duration::days(1);
        }
        d
    }

    /// Gmail's snooze choices: (name, time).
    pub fn snooze(now: chrono::DateTime<Local>) -> Vec<(&'static str, chrono::DateTime<Local>)> {
        let today = now.date_naive();
        let mut v = vec![];
        if now.time() < NaiveTime::from_hms_opt(17, 0, 0).unwrap() {
            v.push(("Later today", at(today, 18, 0)));
        }
        v.push(("Tomorrow", at(today + Duration::days(1), 8, 0)));
        // "this weekend" means the next Saturday (from Saturday or Sunday: the one after)
        if !matches!(now.weekday(), Weekday::Fri | Weekday::Sat) {
            v.push(("This weekend", at(next(today, Weekday::Sat), 8, 0)));
        }
        v.push(("Next week", at(next(today, Weekday::Mon), 8, 0)));
        v
    }

    /// Gmail's schedule send choices.
    pub fn schedule(now: chrono::DateTime<Local>) -> Vec<(&'static str, chrono::DateTime<Local>)> {
        let tomorrow = now.date_naive() + Duration::days(1);
        let mut v = vec![("Tomorrow morning", at(tomorrow, 8, 0)), ("Tomorrow afternoon", at(tomorrow, 13, 0))];
        let monday = next(now.date_naive(), Weekday::Mon);
        if monday != tomorrow {
            v.push(("Monday morning", at(monday, 8, 0)));
        }
        v
    }

    /// A day and a time picked by hand.
    pub fn picked(day: chrono::NaiveDate, h: u32, m: u32) -> chrono::DateTime<Local> {
        at(day, h, m)
    }

    /// "Tue, Dec 24, 8:00 AM", or "Today, 6:00 PM" / "Tomorrow, 8:00 AM".
    pub fn label(t: chrono::DateTime<Local>) -> String {
        let today = Local::now().date_naive();
        let day = if t.date_naive() == today {
            "Today".to_string()
        } else if t.date_naive() == today + Duration::days(1) {
            "Tomorrow".to_string()
        } else if t.year() == today.year() {
            t.format("%a, %b %-d").to_string()
        } else {
            t.format("%a, %b %-d, %Y").to_string()
        };
        format!("{day}, {}", t.format("%-I:%M %p"))
    }

    pub fn from_unix(secs: i64) -> chrono::DateTime<Local> {
        Local.timestamp_opt(secs, 0).single().unwrap_or_else(Local::now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, TimeZone, Timelike, Weekday};

    #[test]
    fn snooze_times() {
        // a Wednesday afternoon
        let now = chrono::Local.with_ymd_and_hms(2026, 12, 23, 15, 0, 0).unwrap();
        let v = when::snooze(now);
        let names: Vec<&str> = v.iter().map(|x| x.0).collect();
        assert_eq!(names, ["Later today", "Tomorrow", "This weekend", "Next week"]);
        assert_eq!(v[0].1.hour(), 18);
        assert_eq!(v[1].1.day(), 24);
        assert_eq!(v[2].1.weekday(), Weekday::Sat);
        assert_eq!(v[3].1.weekday(), Weekday::Mon);
        // in the evening there's no "later today"; on Friday no "this weekend"
        let fri = chrono::Local.with_ymd_and_hms(2026, 12, 25, 20, 0, 0).unwrap();
        let names: Vec<&str> = when::snooze(fri).iter().map(|x| x.0).collect();
        assert_eq!(names, ["Tomorrow", "Next week"]);
        // Sunday: Monday is tomorrow, so no separate "Monday morning" to schedule for
        let sun = chrono::Local.with_ymd_and_hms(2026, 12, 27, 10, 0, 0).unwrap();
        assert_eq!(when::schedule(sun).len(), 2);
    }

    #[test]
    fn rules() {
        let l = Local { muted: vec![("a@x".into(), "t1".into())], blocked: vec![("a@x".into(), "spam@y.com".into())], ..Default::default() };
        let inbox = vec![INBOX.to_string()];
        assert_eq!(rule_for(&l, "a@x", "t1", "friend@z.com", &inbox), (false, true));
        assert_eq!(rule_for(&l, "a@x", "t2", "Spam@Y.com", &inbox), (true, false));
        assert_eq!(rule_for(&l, "a@x", "t2", "friend@z.com", &inbox), (false, false));
        // other accounts and mail I sent are left alone
        assert_eq!(rule_for(&l, "b@x", "t1", "spam@y.com", &inbox), (false, false));
        assert_eq!(rule_for(&l, "a@x", "t1", "a@x", &[SENT.to_string(), INBOX.to_string()]), (false, false));
    }
    /// The window and the helper both write it, and something keeps opening it.
    #[test]
    fn nothing_gets_lost() {
        let d = crate::config::test_folder("local");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("local.json");
        std::thread::scope(|s| {
            for who in ["window", "helper"] {
                let p = &p;
                s.spawn(move || {
                    let last = Mutex::new(None);
                    for n in 1..=40 {
                        update_in(p, &last, |l| l.muted.push((who.into(), n.to_string()))).1.unwrap();
                        assert_eq!(read(p, &last).0.muted.iter().filter(|m| m.0 == who).count(), n);
                    }
                });
            }
            s.spawn(|| crate::disk::tests::nuisance(&p, 30));
        });
        let there = || read(&p, &Mutex::new(None)).0.muted.len();
        assert_eq!(there(), 80);
        // it can't be read, and never could: nothing is written over it
        let t = crate::disk::tests::scanner(&p, 5500);
        let nobody = Mutex::new(None);
        assert!(!read(&p, &nobody).1);
        assert!(update_in(&p, &nobody, |l| l.muted.clear()).1.is_err());
        t.join().unwrap();
        assert_eq!(there(), 80);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
