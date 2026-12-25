//! Gmail features beyond reading and writing: snooze, schedule send, mute, block, emoji
//! reactions, filters, the vacation responder, templates, printing and the attachment viewer.
//! What Gmail's API can't do itself (snoozing, scheduling, muting, blocking) is kept in
//! local.rs and carried out by the background notifier.

use crate::app::{Act, App, Change, Popup, UndoKind};
use crate::bidi::Tip;
use crate::compose::{Compose, Kind};
use crate::find::{Criteria, day_text, read_day};
use crate::local::{self, Scheduled, Snooze, when};
use crate::mail::{Ev, Folder};
use crate::model::*;
use crate::theme::{Pal, bold, font, hex, icon, icon_font};
use crate::widgets::{icon_at, pill};
use chrono::{Datelike, NaiveDate, TimeZone};
use egui::{Align, Align2, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, pos2, vec2};
use serde_json::{Value, json};

/// A day and a time being picked ("Pick date & time").
#[derive(Clone, Debug)]
pub struct Pick {
    /// the day as it's written in its box, and what that is (the last one that could be read)
    pub date: String,
    pub day: NaiveDate,
    /// a day of the month the calendar shows
    pub month: NaiveDate,
    /// the time as it's written in its box, and what that is (None: no time at all)
    pub text: String,
    pub time: Option<(u32, u32)>,
}

impl Pick {
    pub fn new() -> Pick {
        let day = chrono::Local::now().date_naive() + chrono::Duration::days(1);
        Pick { date: day_text(day), day, month: day, text: time_text(8, 0), time: Some((8, 0)) }
    }

    /// The moment that's picked, or what's still wrong with it.
    pub fn at(&self) -> Result<chrono::DateTime<chrono::Local>, &'static str> {
        let day = read_day(&self.date).ok_or("Please enter a date, like Dec 31, 2026.")?;
        let (h, m) = self.time.ok_or("Please enter a time, like 8:00 AM.")?;
        Some(when::picked(day, h, m)).filter(|t| *t > chrono::Local::now()).ok_or("Please pick a time in the future.")
    }
}

/// "Create a filter": what to match, and what to do with it.
#[derive(Clone, Debug, Default)]
pub struct FilterForm {
    pub acct: String,
    /// the filter that's being changed, as Gmail has it (null: it's a new one)
    pub was: Value,
    pub c: Criteria,
    /// 0: what to match, 1: what to do
    pub step: u8,
    /// it was drawn before (the cursor goes into its first box only once)
    pub begun: bool,
    pub archive: bool,
    pub read: bool,
    pub star: bool,
    /// a label to put on (its id), or the name of one that's to be made for it
    pub label: String,
    pub new_label: Option<String>,
    pub never_spam: bool,
    /// 1: always important, 2: never
    pub important: u8,
    pub category: String,
    pub trash: bool,
    /// forward it to this address, one of `forwards` (as far as they're known)
    pub forward: String,
    pub forwards: Vec<String>,
    /// do it to the mail that's there already too: how many conversations that is, and whether
    /// it's even more (None: not known yet)
    pub apply_existing: bool,
    pub found: Option<(u32, bool)>,
}

impl FilterForm {
    /// A filter that's there, to change it.
    pub fn from_json(acct: &str, v: &Value) -> FilterForm {
        let s = |k: &str| v["criteria"][k].as_str().unwrap_or("").to_string();
        let ids = |k: &str| -> Vec<String> { v["action"][k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(|s| s.to_string())).collect() };
        let (add, remove) = (ids("addLabelIds"), ids("removeLabelIds"));
        let adds = |l: &str| add.iter().any(|x| x == l);
        let removes = |l: &str| remove.iter().any(|x| x == l);
        let mut c = Criteria { from: s("from"), to: s("to"), subject: s("subject"), words: s("query"), without: s("negatedQuery"), attachment: v["criteria"]["hasAttachment"] == true, ..Default::default() };
        if let Some((n, smaller)) = size_of(&v["criteria"]) {
            c.set_bytes(n, smaller);
        }
        FilterForm {
            acct: acct.into(),
            was: v.clone(),
            c,
            archive: removes(INBOX),
            read: removes(UNREAD),
            star: adds(STARRED),
            label: add.iter().find(|l| ![STARRED, IMPORTANT, TRASH].contains(&l.as_str()) && !l.starts_with("CATEGORY_")).cloned().unwrap_or_default(),
            never_spam: removes(SPAM),
            important: if adds(IMPORTANT) { 1 } else if removes(IMPORTANT) { 2 } else { 0 },
            category: add.iter().find(|l| l.starts_with("CATEGORY_")).cloned().unwrap_or_default(),
            trash: adds(TRASH),
            forward: v["action"]["forward"].as_str().unwrap_or("").into(),
            ..Default::default()
        }
    }

    /// Labels to add and to take off.
    pub fn changes(&self) -> (Vec<String>, Vec<String>) {
        let (mut add, mut remove): (Vec<String>, Vec<String>) = (vec![], vec![]);
        if self.archive {
            remove.push(INBOX.into());
        }
        if self.read {
            remove.push(UNREAD.into());
        }
        if self.star {
            add.push(STARRED.into());
        }
        if let Some(name) = self.new_label.as_ref().filter(|n| !n.trim().is_empty()) {
            // (its id is known when it's there: see create_filter)
            add.push(format!("new:{}", name.trim()));
        } else if !self.label.is_empty() {
            add.push(self.label.clone());
        }
        if self.never_spam {
            remove.push(SPAM.into());
        }
        match self.important {
            1 => add.push(IMPORTANT.into()),
            2 => remove.push(IMPORTANT.into()),
            _ => {}
        }
        if !self.category.is_empty() {
            add.push(self.category.clone());
        }
        if self.trash {
            add.push(TRASH.into());
        }
        (add, remove)
    }

    pub fn body(&self) -> Value {
        let mut c = serde_json::Map::new();
        for (k, v) in [("from", &self.c.from), ("to", &self.c.to), ("subject", &self.c.subject), ("query", &self.c.words), ("negatedQuery", &self.c.without)] {
            if !v.trim().is_empty() {
                c.insert(k.into(), v.trim().into());
            }
        }
        if self.c.attachment {
            c.insert("hasAttachment".into(), true.into());
        }
        if let Some(n) = self.c.bytes() {
            c.insert("size".into(), n.into());
            c.insert("sizeComparison".into(), if self.c.smaller { "smaller" } else { "larger" }.into());
        }
        let (add, remove) = self.changes();
        let mut a = serde_json::Map::from_iter([("addLabelIds".to_string(), json!(add)), ("removeLabelIds".to_string(), json!(remove))]);
        if !self.forward.is_empty() {
            a.insert("forward".into(), self.forward.clone().into());
        }
        // what the filter had, and the form has no place for
        if let Some(v) = self.was["criteria"].get("excludeChats") {
            c.insert("excludeChats".into(), v.clone());
        }
        json!({ "criteria": c, "action": a })
    }
}

/// The size a filter asks for (in bytes), and whether it's "less than".
fn size_of(criteria: &Value) -> Option<(u64, bool)> {
    let n = criteria["size"].as_u64().filter(|n| *n > 0)?;
    let than = criteria["sizeComparison"].as_str().filter(|s| *s == "larger" || *s == "smaller")?;
    Some((n, than == "smaller"))
}

/// The vacation responder of one account, as edited in Settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Vacation {
    pub acct: String,
    pub on: bool,
    pub subject: String,
    pub body: String,
    pub contacts_only: bool,
    /// only people of the account's own organization
    pub domain_only: bool,
    pub start: NaiveDate,
    pub has_end: bool,
    pub end: NaiveDate,
    pub loading: bool,
    pub saving: bool,
    pub error: Option<String>,
    /// as Gmail has it (null: not known)
    was: Value,
}

/// The day of one of its times. (The last one is the midnight after it, or just before that.)
fn vacation_day(v: &Value, k: &str) -> Option<NaiveDate> {
    let ms = v.get(k).and_then(|x| x.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| x.as_i64()))?;
    Some(when::from_unix((ms - i64::from(k == "endTime")).div_euclid(1000)).date_naive())
}

/// Whether the vacation responder answers mail at this moment.
pub fn is_away(v: &Value) -> bool {
    let ms = |k: &str| v.get(k).and_then(|x| x.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| x.as_i64()));
    let now = chrono::Utc::now().timestamp_millis();
    v["enableAutoReply"] == json!(true) && ms("startTime").is_none_or(|t| t <= now) && ms("endTime").is_none_or(|t| t > now)
}

impl Vacation {
    pub fn new(acct: &str) -> Vacation {
        let today = chrono::Local::now().date_naive();
        Vacation { acct: acct.into(), on: false, subject: String::new(), body: String::new(), contacts_only: false, domain_only: false, start: today, has_end: false, end: today + chrono::Duration::days(7), loading: true, saving: false, error: None, was: Value::Null }
    }

    pub fn from_json(acct: &str, v: &Value) -> Vacation {
        let mut out = Vacation::new(acct);
        out.loading = false;
        out.was = v.clone();
        out.on = v.get("enableAutoReply").and_then(|x| x.as_bool()).unwrap_or(false);
        out.subject = v.get("responseSubject").and_then(|x| x.as_str()).unwrap_or("").to_string();
        out.body = match v.get("responseBodyPlainText").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            Some(t) => t.to_string(),
            None => {
                let h = v.get("responseBodyHtml").and_then(|x| x.as_str()).unwrap_or("");
                let h = h.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n").replace("</p>", "\n").replace("</div>", "\n");
                crate::render::plain_text_of(&crate::render::Compiler::new(&[], None).compile(&crate::html::parse(&h).root)).trim().to_string()
            }
        };
        out.contacts_only = v.get("restrictToContacts").and_then(|x| x.as_bool()).unwrap_or(false);
        out.domain_only = v.get("restrictToDomain").and_then(|x| x.as_bool()).unwrap_or(false);
        // (the days of a vacation that's long over aren't offered for the next one)
        let old = |d: &NaiveDate| !out.on && *d < chrono::Local::now().date_naive();
        let (start, end) = (vacation_day(v, "startTime").filter(|d| !old(d)), vacation_day(v, "endTime").filter(|d| !old(d)));
        out.start = start.unwrap_or(out.start);
        (out.has_end, out.end) = (end.is_some(), end.unwrap_or(out.end));
        out
    }

    /// To be saved: what wasn't changed here stays as Gmail has it.
    pub fn body(&self) -> Value {
        let midnight = |d: NaiveDate| chrono::Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().map(|t| json!(t.timestamp_millis().to_string())).unwrap_or(Value::Null);
        let mut v = if self.was.is_object() { self.was.clone() } else { json!({}) };
        let o = v.as_object_mut().unwrap();
        o.insert("enableAutoReply".into(), json!(self.on));
        o.insert("responseSubject".into(), json!(self.subject));
        o.insert("restrictToContacts".into(), json!(self.contacts_only));
        o.insert("restrictToDomain".into(), json!(self.domain_only));
        // (a message with formatting keeps it, unless its text was changed)
        if self.was.is_null() || self.body != Vacation::from_json("", &self.was).body {
            o.remove("responseBodyHtml");
            o.insert("responseBodyPlainText".into(), json!(self.body));
        }
        if vacation_day(&self.was, "startTime") != Some(self.start) {
            o.insert("startTime".into(), midnight(self.start));
        }
        if !self.has_end {
            o.remove("endTime");
        } else if vacation_day(&self.was, "endTime") != Some(self.end) {
            o.insert("endTime".into(), midnight(self.end + chrono::Duration::days(1)));
        }
        v
    }
}

/// An emoji reaction to a message that's in the same conversation: shown as a chip under that
/// message instead of as a message of its own.
pub fn hidden_reaction(t: &Thread, m: &Message) -> bool {
    m.reaction.is_some() && !m.in_reply_to.is_empty() && t.messages.iter().any(|x| x.reaction.is_none() && x.message_id == m.in_reply_to)
}

/// A filter as Gmail's settings page lists it: what it matches, and what it does.
pub fn describe_filter(v: &Value, labels: &[Label]) -> (String, String) {
    let c = &v["criteria"];
    let mut m = vec![];
    for k in ["from", "to", "subject"] {
        if let Some(s) = c[k].as_str().filter(|s| !s.is_empty()) {
            m.push(format!("{k}:({s})"));
        }
    }
    if let Some(q) = c["query"].as_str().filter(|s| !s.is_empty()) {
        m.push(q.to_string());
    }
    if let Some(q) = c["negatedQuery"].as_str().filter(|s| !s.is_empty()) {
        m.push(format!("-{{{q}}}"));
    }
    if c["hasAttachment"].as_bool() == Some(true) {
        m.push("has:attachment".into());
    }
    m.extend(size_of(c).map(|(n, smaller)| {
        let mut c = Criteria::default();
        c.set_bytes(n, smaller);
        c.query()
    }));
    let a = &v["action"];
    let mut d = vec![];
    for id in a["removeLabelIds"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
        d.push(match id {
            INBOX => "Skip Inbox".to_string(),
            UNREAD => "Mark as read".into(),
            SPAM => "Never send it to Spam".into(),
            IMPORTANT => "Never mark it as important".into(),
            other => format!("Remove label \"{}\"", labels.iter().find(|l| l.id == other).map_or(other, |l| l.name.as_str())),
        });
    }
    for id in a["addLabelIds"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
        d.push(match id {
            STARRED => "Star it".to_string(),
            TRASH => "Delete it".into(),
            IMPORTANT => "Always mark it as important".into(),
            c if c.starts_with("CATEGORY_") => format!("Categorize as {}", system_name(c).unwrap_or(c)),
            other => format!("Apply label \"{}\"", labels.iter().find(|l| l.id == other).map_or(other, |l| l.name.as_str())),
        });
    }
    if let Some(f) = a["forward"].as_str() {
        d.push(format!("Forward to {f}"));
    }
    (m.join(" "), d.join(", "))
}

/// A snooze or send time in a list row: the time today, else the day.
pub fn short_when(secs: i64) -> String {
    let t = when::from_unix(secs);
    if t.date_naive() == chrono::Local::now().date_naive() { t.format("%-I:%M %p").to_string() } else { t.format("%b %-d").to_string() }
}

/// "8:00 AM"
fn time_text(h: u32, m: u32) -> String {
    format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
}

/// A time as people write it: "8:05 PM", "8pm", "20:05", "2005", "8".
fn read_time(s: &str) -> Option<(u32, u32)> {
    let s = s.trim().to_lowercase().replace('.', ":");
    let end = s.find(|c: char| !c.is_ascii_digit() && c != ':').unwrap_or(s.len());
    let (digits, half) = (s[..end].trim_end_matches(':'), s[end..].replace([':', ' '], ""));
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        Some(_) => return None,
        None if digits.len() > 2 => digits.split_at(digits.len() - 2),
        None => (digits, "0"),
    };
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let h = match half.as_str() {
        "" => h,
        "am" | "a" if (1..=12).contains(&h) => h % 12,
        "pm" | "p" if (1..=12).contains(&h) => h % 12 + 12,
        _ => return None,
    };
    (h < 24 && m < 60).then_some((h, m))
}

/// A row of a menu in a dialog: an icon, the text, and something dim on the right.
fn menu_row(ui: &mut egui::Ui, pal: &Pal, ic: Option<&str>, left: &str, right: &str) -> egui::Response {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(6), pal.hover);
    }
    let mut x = r.left() + 10.0;
    if let Some(i) = ic {
        crate::bidi::text(ui.painter(), pos2(x + 8.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(15.0), pal.dim);
        x += 30.0;
    }
    let g = crate::bidi::no_wrap(ui.painter(), left, font(14.0), pal.text);
    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, pal.text);
    if !right.is_empty() {
        crate::bidi::text(ui.painter(), pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, right, font(13.0), pal.dim);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn first_of(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap_or(d)
}

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let f = first_of(d);
    if n >= 0 { f.checked_add_months(chrono::Months::new(n as u32)).unwrap_or(f) } else { f.checked_sub_months(chrono::Months::new((-n) as u32)).unwrap_or(f) }
}

/// A month to pick a day from. `month` is a day of the month shown; days before `min` can't be
/// picked. True when a day was clicked.
pub fn calendar(ui: &mut egui::Ui, pal: &Pal, month: &mut NaiveDate, day: &mut NaiveDate, min: Option<NaiveDate>) -> bool {
    let mut picked = false;
    let cell = 34.0;
    ui.allocate_ui_with_layout(vec2(cell * 7.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(cell * 7.0);
        ui.label(RichText::new(month.format("%B %Y").to_string()).font(bold(14.0)).color(pal.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::widgets::icon_btn(ui, icon::RIGHT, "Next month", 14.0, pal.dim).clicked() {
                *month = add_months(*month, 1);
            }
            if crate::widgets::icon_btn(ui, icon::LEFT, "Previous month", 14.0, pal.dim).clicked() {
                *month = add_months(*month, -1);
            }
        });
    });
    let first = first_of(*month);
    let days = (add_months(first, 1) - first).num_days() as u32;
    let lead = first.weekday().num_days_from_sunday();
    let today = chrono::Local::now().date_naive();
    let (r, _) = ui.allocate_exact_size(vec2(cell * 7.0, cell * 7.0), Sense::hover());
    for (k, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
        crate::bidi::text(ui.painter(), pos2(r.left() + cell * (k as f32 + 0.5), r.top() + cell / 2.0), Align2::CENTER_CENTER, d, font(12.0), pal.faint);
    }
    for n in 1..=days {
        let Some(date) = first.with_day(n) else { continue };
        let k = lead + n - 1;
        let c = pos2(r.left() + cell * ((k % 7) as f32 + 0.5), r.top() + cell * ((k / 7) as f32 + 1.5));
        let cr = Rect::from_center_size(c, vec2(cell - 2.0, cell - 2.0));
        let resp = ui.interact(cr, Id::new(("cal_day", date)), Sense::click());
        let past = min.is_some_and(|m| date < m);
        let on = date == *day;
        if on {
            ui.painter().circle_filled(c, cell / 2.0 - 2.0, pal.accent);
        } else if resp.hovered() && !past {
            ui.painter().circle_filled(c, cell / 2.0 - 2.0, pal.hover);
        }
        if date == today && !on {
            ui.painter().circle_stroke(c, cell / 2.0 - 2.0, Stroke::new(1.0, pal.accent));
        }
        let color = if on { pal.accent_text } else if past { pal.faint.gamma_multiply(0.6) } else { pal.text };
        crate::bidi::text(ui.painter(), c, Align2::CENTER_CENTER, n, font(13.0), color);
        if resp.clicked() && !past {
            *day = date;
            picked = true;
        }
    }
    picked
}

/// A button with a day on it that opens a calendar.
pub fn date_button(ui: &mut egui::Ui, salt: &str, day: &mut NaiveDate, pal: &Pal) -> bool {
    let resp = crate::widgets::boxed(ui, |ui| ui.button(day.format("%b %-d, %Y").to_string()));
    let id = Id::new(("cal_month", salt));
    let mut month = ui.data(|d| d.get_temp::<NaiveDate>(id)).unwrap_or(*day);
    if resp.clicked() {
        month = *day;
    }
    let mut changed = false;
    egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if calendar(ui, pal, &mut month, day, None) {
            changed = true;
            ui.close();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, month));
    changed
}

/// A time of day: typed, or picked from a list.
fn time_box(ui: &mut egui::Ui, pal: &Pal, text: &mut String, time: &mut Option<(u32, u32)>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let was = text.clone();
        let r = crate::edit::text_edit(ui, text, font(15.0), false, "pick_time", |t| t.desired_width(96.0).margin(Margin::symmetric(8, 6)));
        if *text != was {
            *time = read_time(text);
        }
        if time.is_none() {
            ui.painter().rect_stroke(r.rect, CornerRadius::same(4), Stroke::new(1.5, pal.red), egui::StrokeKind::Inside);
        }
        // (once it's left it's written the usual way)
        if let (true, Some((h, m))) = (r.lost_focus(), *time) {
            *text = time_text(h, m);
        }
        let list = crate::widgets::icon_btn(ui, icon::DROP, "", 14.0, pal.dim);
        let fresh = list.clicked();
        egui::Popup::menu(&list).show(|ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                ui.set_width(120.0);
                for k in 0..96 {
                    let t = (k / 4, (k % 4) * 15);
                    let row = ui.selectable_label(*time == Some(t), time_text(t.0, t.1));
                    if fresh && time.is_some_and(|(h, m)| h * 4 + m / 15 == k) {
                        row.scroll_to_me(Some(Align::Center));
                    }
                    if row.clicked() {
                        (*text, *time) = (time_text(t.0, t.1), Some(t));
                    }
                }
            });
        });
    });
}

impl App {
    // ------------------------------------------------------------------ local.json

    /// Changes what's snoozed, scheduled, muted or blocked (in demo mode only the copy in
    /// memory), and makes sure the background helper runs while it has something to do.
    pub fn local_change(&mut self, f: impl FnOnce(&mut local::Local)) {
        if self.demo {
            f(&mut self.local);
            return;
        }
        let (l, done) = local::try_update(|l| {
            f(l);
            l.clone()
        });
        self.local = if done.is_ok() { l } else { local::load() };
        self.local_stamp = local::stamp();
        if let Err(e) = done {
            let text = format!("gmail-rs itself takes care of what's snoozed, scheduled, muted and blocked, and of your templates. It couldn't write down what you did just now: {e}\n\nPlease try again.");
            self.popup = Some(Popup::Error { title: "Couldn't save that".into(), text });
        }
        if !crate::sys::headless() {
            crate::notify::adjust(&self.s);
        }
    }

    /// A conversation as it's on screen (with messages that are on their way), or as it was
    /// loaded.
    pub(crate) fn thread_now(&self, id: &str) -> Option<&Thread> {
        match &self.shown {
            Some((_, t)) if t.id == id => Some(t),
            _ => self.acct()?.threads.get(id),
        }
    }

    /// Picks up what the helper changed (a snooze ended, a message went out).
    pub fn reload_local(&mut self, t: f64) {
        if self.demo || t - self.local_checked < 2.0 {
            return;
        }
        self.local_checked = t;
        if self.heeds_tray {
            self.heed_tray();
        }
        let stamp = local::stamp();
        if stamp == self.local_stamp {
            return;
        }
        self.local_stamp = stamp;
        let l = local::load();
        if l != self.local {
            let lists = l.snoozed != self.local.snoozed || l.scheduled != self.local.scheduled;
            self.local = l;
            if lists {
                self.reload_local_lists();
            }
        }
    }

    /// "Turn off notifications" in the helper's menu near the clock counts here as well: these
    /// settings would turn them on again the next time they're saved.
    pub fn heed_tray(&mut self) {
        let stamp = crate::config::Settings::stamp();
        if self.demo || stamp == self.s_stamp {
            return;
        }
        self.s_stamp = stamp;
        let s = crate::config::Settings::load();
        if !s.unread {
            self.s.notifications = s.notifications;
        }
    }

    /// The Snoozed, Scheduled or Drafts list again, after a change to what's snoozed or scheduled.
    pub fn reload_local_lists(&mut self) {
        if matches!(&self.folder, Folder::Label(l) if l == SNOOZED || l == SCHEDULED || l == DRAFT) {
            let page = self.list().map_or(0, |l| l.page);
            self.load_list(page, true);
        }
    }

    pub fn owner_email(&self, id: &str) -> String {
        self.accts.get(self.owner(id)).map(|a| a.info.email.clone()).unwrap_or_default()
    }

    pub fn muted(&self, id: &str) -> bool {
        self.local.is_muted(&self.owner_email(id), id)
    }

    /// Conversations of this folder that only this PC knows about (snoozed or scheduled here),
    /// soonest first, and rows for scheduled messages Gmail can't list (new ones in demo mode).
    pub fn local_rows(&self, acct: &str, folder: &Folder) -> (Vec<String>, Vec<ThreadSummary>) {
        match folder {
            Folder::Label(l) if l == SNOOZED => {
                let mut v: Vec<&Snooze> = self.local.snoozed.iter().filter(|s| s.acct == acct).collect();
                v.sort_by_key(|s| s.until);
                (v.iter().map(|s| s.thread.clone()).collect(), vec![])
            }
            Folder::Label(l) if l == SCHEDULED => {
                let mut v: Vec<&Scheduled> = self.local.scheduled.iter().filter(|s| s.acct == acct).collect();
                v.sort_by_key(|s| s.at);
                let ids = v.iter().filter(|s| !s.thread.is_empty()).map(|s| s.thread.clone()).collect();
                let rows = v
                    .iter()
                    .map(|s| ThreadSummary {
                        id: if s.thread.is_empty() { s.draft.clone() } else { s.thread.clone() },
                        history_id: 0,
                        snippet: s.snippet.clone(),
                        subject: s.subject.clone(),
                        messages: vec![MsgMeta { id: s.draft.clone(), from_name: String::new(), from_email: acct.to_string(), to: s.to.clone(), date: s.at * 1000, labels: vec![DRAFT.into()], file: false, snippet: s.snippet.clone() }],
                        attachment: false,
                    })
                    .collect();
                (ids, rows)
            }
            _ => (vec![], vec![]),
        }
    }

    /// The subject and sender of a conversation, from whatever is loaded.
    fn about(&self, i: usize, id: &str) -> (String, String) {
        let Some(a) = self.accts.get(i) else { return Default::default() };
        if let Some(t) = a.row(id) {
            let from = t.messages.iter().rev().find(|m| !m.from_email.eq_ignore_ascii_case(&a.info.email)).or(t.messages.last()).map(|m| if m.from_name.is_empty() { m.from_email.clone() } else { m.from_name.clone() }).unwrap_or_default();
            return (t.subject.clone(), from);
        }
        if let Some(t) = a.threads.get(id) {
            let from = t.messages.last().map(|m| if m.from.name.is_empty() { m.from.email.clone() } else { m.from.name.clone() }).unwrap_or_default();
            return (t.subject.clone(), from);
        }
        Default::default()
    }

    // ------------------------------------------------------------------ answers and actions

    pub fn answer_more(&mut self, ev: Ev) {
        match ev {
            Ev::Scheduled { acct: _, res } => match res {
                Ok((entry, c)) => {
                    // (it's in Gmail, all of it)
                    self.store.remove(&c.key);
                    let e = (*entry).clone();
                    self.local_change(|l| {
                        l.scheduled.retain(|x| !(x.acct == e.acct && x.draft == e.draft));
                        l.scheduled.push(e);
                    });
                    let label = when::label(when::from_unix(entry.at));
                    self.toast(format!("Send scheduled for {label}."), Some(UndoKind::Scheduled { entry: *entry, compose: c }));
                    self.reload_local_lists();
                }
                Err((e, c)) => {
                    let id = self.reopen(*c);
                    self.back_to = Some((id, 3));
                    self.popup = Some(Popup::Error { title: "Your message wasn't scheduled".into(), text: format!("{}\n\nThe message is open again, so nothing is lost.", crate::sending::plain(&e)) });
                }
            },
            Ev::Filters { acct, res } => {
                self.filters.insert(acct, Some(res));
            }
            Ev::ClipsFound { acct, to, res } => self.clips_found(&acct, to, res),
            Ev::ClipNames { acct, res } => self.clip_names(&acct, res),
            Ev::Agenda { acct, msg, res } => self.agenda_came(&acct, &msg, res),
            Ev::Answered { acct, msg, answer, before, res } => self.answer_came(acct, msg, answer, before, res),
            Ev::EventAdded { acct, msg, res } => self.event_added(&acct, &msg, res),
            Ev::FilterMade { acct, was, res, but } => match res {
                Ok(f) => {
                    if let Some(Some(Ok(v))) = self.filters.get_mut(&acct) {
                        match v.iter().position(|x| !was.is_empty() && x["id"] == was) {
                            Some(k) => v[k] = f,
                            None => v.push(f),
                        }
                    }
                    match but {
                        // (what's there now may not be what was meant)
                        Some(text) => {
                            self.toast(text, None);
                            self.acts.push(Act::LoadFilters(acct.clone()));
                        }
                        None => {
                            self.toast(if was.is_empty() { "Your filter was created." } else { "Your filter was updated." }, None);
                        }
                    }
                    if self.idx_of(&acct) == Some(self.cur) && !self.demo {
                        self.acts.push(Act::Refresh);
                    }
                }
                Err(e) => self.settings_error(&acct, if was.is_empty() { "create the filter" } else { "change the filter" }, e),
            },
            Ev::FilterFits { acct, q, found, forwards } => {
                if let Some(Popup::Filter(f)) = self.popup.as_mut().filter(|p| matches!(p, Popup::Filter(f) if f.acct == acct && f.c.query() == q)) {
                    (f.found, f.forwards) = (found, forwards);
                }
            }
            Ev::FilterGone { acct, id: _, res } => match res {
                Ok(()) => {
                    self.toast("Filter deleted.", None);
                }
                Err(e) => {
                    self.settings_error(&acct, "delete the filter", e);
                    self.acts.push(Act::LoadFilters(acct));
                }
            },
            Ev::Vacation { acct, res } => {
                if let (Some(i), Ok(v)) = (self.idx_of(&acct), &res) {
                    self.accts[i].away = (v["enableAutoReply"] == json!(true)).then(|| v.clone());
                }
                // (not over what's being changed)
                if let Some(v) = self.vacation.as_mut().filter(|v| v.acct == acct && v.loading) {
                    match res {
                        Ok(j) => *v = Vacation::from_json(&acct, &j),
                        Err(e) => {
                            v.loading = false;
                            v.error = Some(e);
                        }
                    }
                }
            }
            Ev::VacationSaved { acct, res } => {
                if let Some(v) = self.vacation.as_mut().filter(|v| v.acct == acct) {
                    v.saving = false;
                }
                match res {
                    Ok(now) => {
                        let on = now["enableAutoReply"] == json!(true);
                        if let Some(v) = self.vacation.as_mut().filter(|v| v.acct == acct) {
                            v.on = on;
                            v.was = now.clone();
                        }
                        if let Some(i) = self.idx_of(&acct) {
                            self.accts[i].away = on.then_some(now);
                        }
                        self.toast(if on { "Your vacation responder is on." } else { "Your vacation responder is off." }, None);
                    }
                    Err(e) => self.settings_error(&acct, "save the vacation responder", e),
                }
            }
            Ev::SentName { acct, name, res } => match res {
                Ok(()) => self.name_set(&acct, name),
                Err(e) => self.settings_error(&acct, "change the name", e),
            },
            other => self.answer_viewer(other),
        }
    }

    fn set_sent_name(&mut self, acct: String, name: String) {
        if self.demo {
            return self.name_set(&acct, name);
        }
        let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) else { return };
        self.hub.must(move || Ev::SentName { res: api.set_sent_name(&acct, &name), acct, name });
    }

    fn name_set(&mut self, acct: &str, name: String) {
        let Some(i) = self.idx_of(acct) else { return };
        self.sent_as(i, name);
        let name = self.accts[i].info.sender().name;
        self.toast(format!("Mail you send from {acct} says \"{name}\" now."), None);
    }

    /// A settings change was refused: for want of the settings permission, offer to sign in
    /// again (which asks for it).
    fn settings_error(&mut self, acct: &str, what: &str, e: String) {
        if e == crate::auth::MORE_ACCESS {
            self.popup = Some(Popup::Confirm { title: "", text: format!("{e}\n\nAccount: {acct}"), ok: "Sign in again".into(), act: Act::SignInAs(acct.to_string()) });
        } else {
            self.toast(format!("Couldn't {what}. {}", crate::sending::plain(&e)), None);
        }
    }

    pub fn act_more(&mut self, a: Act) {
        match a {
            Act::Snooze { ids, until } => self.snooze(ids, until),
            Act::Unsnooze(ids) => self.unsnooze(ids),
            Act::Mute(ids, on) => self.mute(ids, on),
            Act::Block { acct, email, on } => self.block(acct, email, on),
            Act::Schedule { compose, at } => self.schedule(compose, at),
            Act::CancelSchedule(t) => self.cancel_schedule(&t),
            Act::React { msg, emoji } => self.react(&msg, emoji),
            Act::Print(t) => self.print(&t),
            Act::DownloadEml(m) => self.download_message(&m),
            Act::CreateFilter(f) => self.create_filter(*f),
            Act::DeleteFilter { acct, id } => self.delete_filter(acct, id),
            Act::LoadFilters(acct) => self.load_filters(acct),
            Act::LoadVacation(acct) => self.load_vacation(acct),
            Act::SaveVacation(v) => self.save_vacation(*v),
            Act::EndVacation(acct) => {
                let Some(mut v) = self.idx_of(&acct).and_then(|i| self.accts[i].away.clone()) else { return };
                v["enableAutoReply"] = json!(false);
                self.put_vacation(acct, v);
            }
            Act::SignInAs(email) => {
                self.start_sign_in(Some(email.clone()));
                if self.signing_in.is_some() {
                    self.toast(format!("Finish signing in to {email} in your browser."), None);
                }
            }
            Act::SetSentName { acct, name } => self.set_sent_name(acct, name),
            Act::SaveTemplate { compose, name, replace } => self.save_template(compose, name, replace),
            Act::DeleteTemplate(name) => {
                self.local_change(|l| l.templates.retain(|t| t.name != name));
                self.toast(format!("Template \"{name}\" deleted."), None);
            }
            Act::RemoveAndGo(ids, newer) => {
                let applies = match self.folder.home_label() {
                    Some(h) if h != INBOX => !self.folder.is_trash_or_spam(),
                    _ => self.any_has(&ids, INBOX),
                };
                if !applies {
                    self.acts.push(Act::Neighbor(if newer { -1 } else { 1 }));
                    return;
                }
                let saved = self.s.after_action;
                self.s.after_action = if newer { crate::config::AfterAction::Newer } else { crate::config::AfterAction::Older };
                self.remove_from_view(ids);
                self.s.after_action = saved;
            }
            Act::Preview { msg, att } => self.open_preview(&msg, att),
            Act::OpenClip { thread, msg, name } => self.open_clip(&thread, &msg, &name),
            Act::Answer { msg, answer } => self.answer_invite(&msg, answer),
            Act::AddEvent(msg) => self.add_event(&msg),
            Act::AskAgenda(msg) => {
                if let Some(Some(i)) = self.invites.get_mut(&msg) {
                    i.failed = false;
                }
                self.ask_agenda(&msg);
            }
            Act::TrashMessage { msg, undo } => self.trash_message(&msg, undo),
            Act::UnreadFrom(msg) => self.unread_from(&msg),
            Act::PrintMessage(msg) => self.print_message(&msg),
            Act::PrintFile => self.print_viewed(),
            _ => {}
        }
    }

    /// "Delete this message", and taking it back.
    fn trash_message(&mut self, msg: &str, undo: bool) {
        let me = self.me();
        let Some(t) = self.shown_now().cloned() else { return };
        let left = t.messages.iter().filter(|m| !m.has(TRASH) && !m.has(DRAFT) && m.id != msg && !hidden_reaction(&t, m)).count();
        if !undo && left == 0 {
            // that's all there is of it
            self.trash(vec![t.id.clone()], false);
            return;
        }
        if undo {
            // back to where the rest of the conversation is
            let inbox = t.messages.iter().any(|m| m.has(INBOX));
            self.label_message(&me, &t.id, &[msg.to_string()], Change::Untrash(inbox));
            self.toast("Message restored.", None);
        } else {
            let inbox = t.messages.iter().any(|m| m.id == msg && m.has(INBOX));
            self.show_hidden = false;
            // the newest one that's left is open, as always
            if let Some(m) = t.messages.iter().rev().find(|m| !m.has(TRASH) && !m.has(DRAFT) && m.id != msg && !hidden_reaction(&t, m)) {
                self.expanded.insert(m.id.clone());
            }
            self.label_message(&me, &t.id, &[msg.to_string()], Change::Trash);
            self.toast("Message moved to Trash.", Some(UndoKind::Message(me, t.id.clone(), msg.to_string(), inbox)));
        }
    }

    /// "Mark unread from here": this message and those after it; then back to the list.
    fn unread_from(&mut self, msg: &str) {
        let me = self.me();
        let Some(t) = self.shown_now().cloned() else { return };
        let ids: Vec<String> = t.messages.iter().skip_while(|m| m.id != msg).filter(|m| !m.has(DRAFT) && !m.id.starts_with("out:")).map(|m| m.id.clone()).collect();
        self.label_message(&me, &t.id, &ids, Change::Unread);
        self.acts.push(Act::CloseThread);
    }

    // ------------------------------------------------------------------ snooze, mute, block

    pub fn snooze(&mut self, ids: Vec<String>, until: i64) {
        if ids.is_empty() {
            return;
        }
        let mut entries = vec![];
        for (i, group) in self.by_owner(&ids) {
            let acct = self.accts[i].info.email.clone();
            for id in group {
                let (subject, from) = self.about(i, &id);
                entries.push(Snooze { acct: acct.clone(), thread: id, until, subject, from });
            }
        }
        let e = entries.clone();
        self.local_change(|l| {
            for s in e {
                l.snoozed.retain(|x| !(x.acct == s.acct && x.thread == s.thread));
                l.snoozed.push(s);
            }
        });
        // out of the inbox until then; the open conversation closes (or the next one opens)
        let leaves = self.folder.home_label() == Some(INBOX);
        if !leaves {
            self.after_leaving(&ids);
        }
        let undos = self.modify(ids, vec![], vec![INBOX.into()], None, leaves, false);
        let n = entries.len();
        let text = format!("{} until {}.", if n == 1 { "Snoozed".to_string() } else { format!("{n} conversations snoozed") }, when::label(when::from_unix(until)));
        self.toast(text, Some(UndoKind::Rules { snoozed: entries, muted: vec![], then: Box::new(UndoKind::Many(undos)) }));
        self.reload_local_lists();
    }

    pub fn unsnooze(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let pairs: Vec<(String, String)> = ids.iter().map(|id| (self.owner_email(id), id.clone())).collect();
        self.local_change(|l| l.snoozed.retain(|x| !pairs.iter().any(|(a, t)| *a == x.acct && *t == x.thread)));
        let n = ids.len();
        let drop = matches!(&self.folder, Folder::Label(l) if l == SNOOZED);
        self.modify(ids, vec![INBOX.into()], vec![], Some(if n == 1 { "Conversation unsnoozed. It's back in your inbox.".into() } else { format!("{n} conversations unsnoozed.") }), drop, false);
    }

    pub fn mute(&mut self, ids: Vec<String>, on: bool) {
        if ids.is_empty() {
            return;
        }
        let pairs: Vec<(String, String)> = ids.iter().map(|id| (self.owner_email(id), id.clone())).collect();
        let n = ids.len();
        if !on {
            self.local_change(|l| l.muted.retain(|x| !pairs.contains(x)));
            self.toast(if n == 1 { "Conversation unmuted.".to_string() } else { format!("{n} conversations unmuted.") }, None);
            return;
        }
        // (taking it back unmutes what wasn't muted before, and nothing else)
        let new: Vec<(String, String)> = pairs.into_iter().filter(|x| !self.local.muted.contains(x)).collect();
        let p = new.clone();
        self.local_change(|l| l.muted.extend(p));
        let leaves = self.folder.home_label() == Some(INBOX);
        if !leaves {
            self.after_leaving(&ids);
        }
        let undos = self.modify(ids, vec![], vec![INBOX.into()], None, leaves, false);
        let text = if n == 1 { "Conversation muted.".to_string() } else { format!("{n} conversations muted.") };
        self.toast(text, Some(UndoKind::Rules { snoozed: vec![], muted: new, then: Box::new(UndoKind::Many(undos)) }));
    }

    pub fn block(&mut self, acct: String, email: String, on: bool) {
        let e = email.to_lowercase();
        let a = acct.clone();
        if on {
            self.local_change(|l| {
                if !l.is_blocked(&a, &e) {
                    l.blocked.push((a, e));
                }
            });
            self.toast(format!("You have blocked {email}. New messages from them will go to Spam."), None);
        } else {
            self.local_change(|l| l.blocked.retain(|x| !(x.0 == a && x.1.eq_ignore_ascii_case(&e))));
            self.toast(format!("You have unblocked {email}."), None);
        }
    }

    // ------------------------------------------------------------------ schedule send

    /// Saves the message in Gmail as a draft; the helper sends it when it's time.
    fn schedule(&mut self, id: u64, at: i64) {
        if !self.recipients_ok(id) {
            return;
        }
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        // files that are still being read belong to it too
        if self.composes[p].ui.loading > 0 {
            self.acts.push(Act::Schedule { compose: id, at });
            self.ctx.request_repaint_after(std::time::Duration::from_millis(150));
            return;
        }
        let mut c = self.composes.remove(p);
        c.closing = false;
        self.store.save(&c);
        self.s.last_scheduled = at;
        self.s.save();
        let acct = c.from.email.clone();
        let entry = Scheduled { acct: acct.clone(), thread: c.thread.clone().unwrap_or_default(), at, subject: c.subject.clone(), to: crate::sending::header(&c.everyone()), snippet: c.snippet(), ..Default::default() };
        if self.demo {
            let e = Scheduled { draft: format!("demo-draft-{}", c.id), ..entry };
            self.hub.send_now(Ev::Scheduled { acct, res: Ok((Box::new(e), Box::new(c))) });
            return;
        }
        let Some(api) = self.api_of(&acct) else {
            self.hub.send_now(Ev::Scheduled { acct, res: Err((crate::auth::REAUTH.into(), Box::new(c))) });
            return;
        };
        let ticket = c.draft.ticket();
        self.hub.must(move || {
            let mut res = Ok(None);
            for pause in [0, 1, 3] {
                std::thread::sleep(std::time::Duration::from_secs(pause));
                res = c.finish_files(&api).and_then(|()| c.draft.save(&api, ticket, c.print(), || crate::mime::build(&c.outgoing()), c.thread.as_deref(), &|_| {}));
                if !matches!(&res, Err(e) if crate::api::is_temporary(e)) {
                    break;
                }
            }
            let res = match res {
                Ok(Some(d)) => Ok((Box::new(Scheduled { draft: d.id, thread: d.thread, saved: d.at, ..entry }), Box::new(c))),
                Ok(None) => Err(("the draft was deleted".into(), Box::new(c))),
                Err(e) => Err((e, Box::new(c))),
            };
            Ev::Scheduled { acct, res }
        });
    }

    /// The messages in these conversations that were to be sent later stay drafts. Returns them,
    /// without those that are being sent this very moment.
    pub(crate) fn unschedule(&mut self, ids: &[String]) -> Vec<Scheduled> {
        let mut out: Vec<Scheduled> = vec![];
        for (i, ids) in self.by_owner(ids) {
            let Some(acct) = self.accts.get(i).map(|a| a.info.email.clone()) else { continue };
            out.extend(ids.iter().filter_map(|id| self.local.scheduled_in(&acct, id).cloned()));
        }
        if out.is_empty() {
            return out;
        }
        let same = |a: &Scheduled, b: &Scheduled| a.acct == b.acct && a.draft == b.draft;
        self.local_change(|l| {
            out.retain(|e| l.scheduled.iter().any(|x| same(x, e) && !(x.asked && x.error.is_empty())));
            l.scheduled.retain(|x| !out.iter().any(|e| same(x, e)));
        });
        out
    }

    /// "Cancel send" for the conversations that are checked in Scheduled.
    pub(crate) fn cancel_sends(&mut self, ids: Vec<String>) {
        if let [one] = &ids[..] {
            self.selected.remove(one);
            self.cancel_schedule(one);
            return;
        }
        let n = self.unschedule(&ids).len();
        self.selected.clear();
        self.toast(if n == ids.len() { format!("Sending cancelled. The {n} messages are back in Drafts.") } else { format!("{n} of {} cancelled. The others are being sent already.", ids.len()) }, None);
        self.reload_local_lists();
    }

    fn cancel_schedule(&mut self, thread: &str) {
        let i = self.owner(thread);
        let acct = self.accts.get(i).map(|a| a.info.email.clone()).unwrap_or_default();
        if self.local.scheduled_in(&acct, thread).is_none() {
            return;
        }
        if self.unschedule(&[thread.to_string()]).is_empty() {
            self.toast("It's too late to cancel: the message is being sent.", None);
            return;
        }
        self.toast("Sending cancelled. The message is back in Drafts.", None);
        self.reload_local_lists();
        // open it to edit, like Gmail
        let here = i == self.cur && self.open.as_deref() == Some(thread);
        match self.accts[i].threads.get(thread).cloned() {
            Some(t) => {
                let Some(m) = t.messages.iter().rev().find(|m| m.has(DRAFT)) else { return };
                if here && t.messages.iter().any(|m| !m.has(DRAFT)) {
                    self.open_drafts(i, &t);
                    if let Some(c) = self.composes.iter_mut().find(|c| c.draft.is_message(&m.id)) {
                        (c.focus, c.ui.reveal) = (3, 4);
                    }
                } else {
                    if here {
                        self.open = None;
                    }
                    self.edit_draft(i, m);
                }
            }
            None if !self.demo => self.acts.push(Act::EditDraft(thread.to_string())),
            None => {}
        }
    }

    // ------------------------------------------------------------------ reactions

    /// Whether Gmail would offer reactions to this message (its rules: not to mailing lists,
    /// big groups or mail you got as Bcc, and at most 20 of yours).
    pub fn can_react(&self, m: &Message) -> bool {
        let me = self.me();
        if m.has(DRAFT) || m.reaction.is_some() || m.message_id.is_empty() || m.unsubscribe.is_some() || m.unsub_mailto.is_some() {
            return false;
        }
        if m.to.len() + m.cc.len() > 20 {
            return false;
        }
        // (nor when answers go to somebody else than who wrote it)
        if m.reply_to.iter().any(|a| !a.email.eq_ignore_ascii_case(&m.from.email)) {
            return false;
        }
        let mine = m.from.email.eq_ignore_ascii_case(&me);
        let listed = m.to.iter().chain(m.cc.iter()).any(|a| a.email.eq_ignore_ascii_case(&me));
        if !mine && !listed {
            return false;
        }
        let n = self.thread_now(&m.thread_id).map_or(0, |t| t.messages.iter().filter(|x| x.reaction.is_some() && x.in_reply_to == m.message_id && x.from.email.eq_ignore_ascii_case(&me)).count());
        n < 20
    }

    /// The reactions to a message: (emoji as it's drawn, who, whether one is mine).
    pub fn reactions_for(&self, thread: &str, message_id: &str) -> Vec<(String, Vec<String>, bool)> {
        if message_id.is_empty() {
            return vec![];
        }
        let me = self.me();
        let Some(t) = self.thread_now(thread) else { return vec![] };
        let mut v: Vec<(String, Vec<String>, bool)> = vec![];
        for x in t.messages.iter().filter(|x| x.in_reply_to == message_id) {
            let Some(e) = x.reaction.as_deref().map(crate::emoji::drawn) else { continue };
            let mine = x.from.email.eq_ignore_ascii_case(&me);
            let who = if mine { "You".to_string() } else if x.from.name.is_empty() { x.from.email.clone() } else { x.from.name.clone() };
            match v.iter_mut().find(|r| r.0 == e) {
                Some(r) => {
                    if !r.1.contains(&who) {
                        r.1.push(who);
                    }
                    r.2 |= mine;
                }
                None => v.push((e, vec![who], mine)),
            }
        }
        v
    }

    /// Sends a reaction (Gmail's are messages of their own). It's shown at once, like every
    /// message on its way.
    fn react(&mut self, msg: &str, emoji: String) {
        let Some(m) = self.message(msg).cloned() else { return };
        let Some(info) = self.acct().map(|a| a.info.clone()) else { return };
        if !self.can_react(&m) {
            self.toast("Reactions can't be sent to this message.", None);
            return;
        }
        let mut c = Compose::reply(self.next_id, &info, &m, Kind::ReplyAll, "");
        self.next_id += 1;
        c.body = emoji.clone();
        c.rich = Default::default();
        (c.quote_html, c.quote_text) = (None, None);
        c.files.clear();
        // Gmail's rule: In-Reply-To holds just the message reacted to
        c.in_reply_to = m.message_id.clone();
        c.reaction = Some(emoji);
        self.send(c);
    }

    /// The reactions under a message, and a button to add one.
    pub fn reactions_ui(&mut self, ui: &mut egui::Ui, m: &Message) {
        let reacts = self.reactions_for(&m.thread_id, &m.message_id);
        if reacts.is_empty() {
            return;
        }
        let pal = self.pal;
        let can = self.can_react(m);
        ui.add_space(10.0);
        crate::reader::text_row(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (e, who, mine) in reacts {
                let text = format!("{e}  {}", who.len());
                let g = crate::bidi::no_wrap(ui.painter(), &text, font(14.0), pal.text);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 30.0), Sense::click());
                let fill = if mine { pal.nav_on } else if resp.hovered() { pal.hover } else { pal.chip };
                ui.painter().rect_filled(r, CornerRadius::same(15), fill);
                if mine {
                    ui.painter().rect_stroke(r.shrink(0.5), CornerRadius::same(15), Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
                }
                ui.painter().galley(r.center() - g.size() / 2.0, g, pal.text);
                let resp = resp.tip(who.join(", "));
                if resp.clicked() && !mine && can {
                    self.acts.push(Act::React { msg: m.id.clone(), emoji: crate::emoji::written(&e) });
                }
            }
            if can {
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 30.0), Sense::click());
                ui.painter().rect_stroke(r.shrink(0.5), CornerRadius::same(15), Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
                if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(15), pal.hover);
                }
                crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, icon::SMILE, icon_font(14.0), pal.dim);
                let resp = resp.tip("Add emoji reaction");
                self.emoji_menu(&resp, &m.id);
            }
        });
    }

    /// The emoji to react with, under a button.
    pub fn emoji_menu(&mut self, resp: &egui::Response, msg: &str) {
        let id = egui::Popup::default_response_id(resp);
        let was = egui::Popup::is_id_open(&resp.ctx, id);
        // (from the ⋮ menu, which is closed by now: at the message's own smiley)
        if self.react_to.take_if(|r| r == msg).is_some() {
            egui::Popup::open_id(&resp.ctx, id);
        }
        let mut picked = None;
        egui::Popup::menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            picked = self.pick_emoji(ui, resp.clicked() || !was);
            if picked.is_some() {
                ui.close();
            }
        });
        if let Some(emoji) = picked {
            self.acts.push(Act::React { msg: msg.to_string(), emoji });
        }
    }

    /// The emoji picker inside a popup, which was opened just now (`first`) or before.
    pub fn pick_emoji(&mut self, ui: &mut egui::Ui, first: bool) -> Option<String> {
        if first {
            self.emoji_find.clear();
            self.emoji_often = crate::emoji::often(&self.s.emoji);
        }
        let picked = crate::emoji::picker(ui, &self.pal, &mut self.emoji_find, first, &self.emoji_often)?;
        self.s.emoji.retain(|e| crate::emoji::drawn(e) != crate::emoji::drawn(&picked));
        self.s.emoji.insert(0, picked.clone());
        self.s.emoji.truncate(18);
        self.s.save();
        Some(picked)
    }

    /// The smiley in a message's header: react to it.
    pub fn react_button(&mut self, ui: &mut egui::Ui, r: Rect, m: &Message) {
        let pal = self.pal;
        let resp = icon_at(ui, r, Id::new(("react", &m.id)), icon::SMILE, "Add emoji reaction", 15.0, pal.dim, pal.hover);
        self.emoji_menu(&resp, &m.id);
    }

    // ------------------------------------------------------------------ filters, vacation

    /// "Filter messages like these": a filter from the senders of these conversations.
    pub fn filter_like(&mut self, ids: &[String]) {
        let Some(first) = ids.first() else { return };
        let i = self.owner(first);
        let Some(a) = self.accts.get(i) else { return };
        let mut from: Vec<String> = vec![];
        for id in ids {
            let sender = a.row(id).and_then(|t| t.messages.iter().find(|m| !m.from_email.eq_ignore_ascii_case(&a.info.email)).map(|m| m.from_email.clone())).or_else(|| a.threads.get(id).and_then(|t| t.messages.iter().find(|m| !m.from.email.eq_ignore_ascii_case(&a.info.email)).map(|m| m.from.email.clone())));
            if let Some(s) = sender {
                if !from.iter().any(|f| f.eq_ignore_ascii_case(&s)) {
                    from.push(s);
                }
            }
        }
        self.popup = Some(Popup::Filter(Box::new(FilterForm { acct: a.info.email.clone(), c: Criteria { from: from.join(" OR "), ..Default::default() }, ..Default::default() })));
    }

    fn load_filters(&mut self, acct: String) {
        self.filters.insert(acct.clone(), None);
        if self.demo {
            let sample = vec![
                json!({ "id": "demo1", "criteria": { "from": "newsletter@trailhead.example" }, "action": { "removeLabelIds": [INBOX], "addLabelIds": [CAT_PROMOTIONS] } }),
                json!({ "id": "demo2", "criteria": { "subject": "invoice", "hasAttachment": true }, "action": { "addLabelIds": [STARRED, IMPORTANT] } }),
            ];
            self.hub.send_now(Ev::Filters { acct, res: Ok(sample) });
            return;
        }
        let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) else { return };
        self.hub.run(move || Ev::Filters { res: api.filters(), acct });
    }

    /// Looks up what the second page of the form shows: how much mail it's about, and where it
    /// could be forwarded to.
    fn filter_fits(&mut self, f: &mut FilterForm) {
        f.found = None;
        if self.demo {
            f.found = Some((3, false));
            return;
        }
        let Some(api) = self.api_of(&f.acct) else { return };
        let (acct, q) = (f.acct.clone(), f.c.query());
        self.hub.run(move || Ev::FilterFits { found: api.found(&q).ok(), forwards: api.forwards().unwrap_or_default(), acct, q });
    }

    fn create_filter(&mut self, f: FilterForm) {
        let acct = f.acct.clone();
        let mut f = f;
        // a label that's there already isn't made again
        let new = f.new_label.take().map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let there = |n: &str| self.accts.iter().find(|a| a.info.email == acct)?.labels.iter().find(|l| !l.system && l.name.eq_ignore_ascii_case(n)).map(|l| l.id.clone());
        let new = match new.as_deref().map(|n| (n, there(n))) {
            Some((_, Some(id))) => {
                f.label = id;
                None
            }
            Some((n, None)) => Some(n.to_string()),
            None => None,
        };
        let body = f.body();
        let was = f.was["id"].as_str().unwrap_or("").to_string();
        // nothing was changed (and Gmail refuses a filter that's there already)
        let same = |k: &str, l: &str| body[k][l].as_array().map_or(0, |x| x.len()) == f.was[k][l].as_array().map_or(0, |x| x.len()) && body[k][l].as_array().into_iter().flatten().all(|x| f.was[k][l].as_array().into_iter().flatten().any(|y| x == y));
        if new.is_none() && !was.is_empty() && !f.apply_existing && body["criteria"] == f.was["criteria"] && same("action", "addLabelIds") && same("action", "removeLabelIds") && body["action"]["forward"] == f.was["action"]["forward"] {
            self.toast("Your filter was updated.", None);
            return;
        }
        if self.demo {
            let mut v = body;
            v["id"] = json!(format!("demo{}", self.next_id));
            self.next_id += 1;
            self.hub.send_now(Ev::FilterMade { acct, was, res: Ok(v), but: None });
            return;
        }
        let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) else { return };
        let (q, apply) = (f.c.query(), f.apply_existing);
        let tell = self.hub.teller();
        self.hub.must(move || {
            let (mut f, mut body) = (f, body);
            if let Some(name) = new {
                match api.create_label(&name) {
                    Ok(l) => {
                        f.label = l.id.clone();
                        body = f.body();
                        tell(Ev::NewLabel { acct: acct.clone(), res: Ok(l), apply_to: vec![] });
                    }
                    Err(e) => return Ev::FilterMade { acct, was, res: Err(e), but: None },
                }
            }
            let (add, remove) = f.changes();
            // (Gmail's API can't change a filter: the new one goes in, then the old one goes. When
            // only "also apply" was asked for, the one that's there stays.)
            let res = if !was.is_empty() && body["criteria"] == f.was["criteria"] && api.filters().is_ok_and(|v| v.iter().any(|x| x["id"] == was && x["action"] == body["action"])) { Ok(f.was.clone()) } else { api.create_filter(&body) };
            let mut but = None;
            if let Ok(new) = &res {
                if !was.is_empty() && new["id"] != was {
                    if let Err(e) = api.delete_filter(&was).or_else(|e| if crate::api::is_gone(&e) { Ok(()) } else { Err(e) }) {
                        but = Some(format!("The changed filter is there, but the old one couldn't be deleted: {}", crate::sending::plain(&e)));
                    }
                }
            }
            // "Also apply filter to matching conversations"
            if res.is_ok() && apply {
                let (add, remove): (Vec<&str>, Vec<&str>) = (add.iter().map(|s| s.as_str()).collect(), remove.iter().map(|s| s.as_str()).collect());
                if let Err(e) = api.modify_found(&[], &q, &add, &remove) {
                    but = Some(format!("The filter is there, but it couldn't be applied to the mail you have: {}", crate::sending::plain(&e)));
                }
            }
            Ev::FilterMade { acct, was, res, but }
        });
    }

    fn delete_filter(&mut self, acct: String, id: String) {
        if let Some(Some(Ok(v))) = self.filters.get_mut(&acct) {
            v.retain(|f| f["id"].as_str() != Some(id.as_str()));
        }
        if self.demo {
            self.hub.send_now(Ev::FilterGone { acct, id, res: Ok(()) });
            return;
        }
        let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) else { return };
        self.hub.must(move || Ev::FilterGone { res: api.delete_filter(&id), acct, id });
    }

    fn load_vacation(&mut self, acct: String) {
        self.vacation = Some(Vacation::new(&acct));
        if self.demo {
            self.hub.send_now(Ev::Vacation { acct, res: Ok(json!({ "enableAutoReply": false })) });
            return;
        }
        let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) else { return };
        self.hub.run(move || Ev::Vacation { res: api.vacation(), acct });
    }

    fn save_vacation(&mut self, v: Vacation) {
        if v.on && v.has_end && v.end < v.start {
            self.toast("The last day can't be before the first day.", None);
            return;
        }
        if v.on && v.subject.trim().is_empty() && v.body.trim().is_empty() {
            self.toast("Please write a subject or a message for your vacation responder.", None);
            return;
        }
        self.put_vacation(v.acct.clone(), v.body());
    }

    fn put_vacation(&mut self, acct: String, body: Value) {
        if self.vacation.as_ref().is_some_and(|v| v.acct == acct && v.saving) {
            return;
        }
        if let Some(x) = self.vacation.as_mut().filter(|x| x.acct == acct) {
            x.saving = true;
        }
        if self.demo {
            self.hub.send_now(Ev::VacationSaved { acct, res: Ok(body) });
            return;
        }
        let Some(api) = self.idx_of(&acct).and_then(|i| self.accts[i].api.clone()) else { return };
        self.hub.must(move || Ev::VacationSaved { res: api.set_vacation(&body).map(|_| body), acct });
    }

    /// The line over everything that says the vacation responder is on, as in Gmail.
    pub fn away_banner(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let many = self.folder.is_unified();
        let here = self.accts.iter().enumerate().filter(|(i, a)| (many || *i == self.cur) && !a.signed_out());
        let Some((i, me, subject)) = here.filter_map(|(i, a)| Some((i, a.info.email.clone(), a.away.as_ref().filter(|v| is_away(v))?["responseSubject"].as_str().unwrap_or("").trim().to_string()))).next() else { return };
        let busy = self.vacation.as_ref().is_some_and(|v| v.acct == me && v.saving);
        Frame::new().fill(if pal.dark { hex(0x41331c) } else { hex(0xfef7e0) }).corner_radius(CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 }).inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let text = if many { format!("{me}: your vacation responder is on") } else if subject.is_empty() { "Your vacation responder is on".into() } else { subject };
                let g = crate::bidi::truncated(ui.painter(), &text, crate::theme::medium(14.0), pal.text, (ui.available_width() - 230.0).max(120.0));
                ui.label(g).tip("Your vacation responder is on: it answers the mail that comes in.");
                if busy {
                    ui.label(RichText::new("Ending…").color(pal.dim));
                } else if crate::widgets::link(ui, &pal, None, "End now").clicked() {
                    self.acts.push(Act::EndVacation(me));
                }
                if crate::widgets::link(ui, &pal, None, "Vacation settings").clicked() {
                    if i != self.cur {
                        self.acts.push(Act::Switch(i));
                    }
                    self.acts.push(Act::Settings);
                    (self.settings_tab, self.settings_to) = (0, "Vacation responder:");
                }
            });
        });
    }

    // ------------------------------------------------------------------ the reader's notices

    /// Above the messages: snoozed until…, scheduled for…, muted, with the way back.
    pub fn status_ui(&mut self, ui: &mut egui::Ui, thread: &str) {
        let pal = self.pal;
        let me = self.me();
        let mut lines: Vec<(&str, String, &str, Act)> = vec![];
        if let Some(s) = self.local.snooze_of(&me, thread) {
            lines.push((icon::CLOCK, format!("Snoozed until {}", when::label(when::from_unix(s.until))), "Unsnooze", Act::Unsnooze(vec![thread.into()])));
        }
        if let Some(s) = self.local.scheduled_in(&me, thread) {
            let mut text = format!("Send scheduled for {}", when::label(when::from_unix(s.at)));
            if !s.error.is_empty() {
                text += &format!(" (it didn't go yet: {}; trying again)", s.error);
            }
            lines.push((icon::SCHEDULE, text, "Cancel send", Act::CancelSchedule(thread.into())));
        }
        if self.local.is_muted(&me, thread) {
            lines.push((icon::BELL, "This conversation is muted. New messages in it skip your inbox.".into(), "Unmute", Act::Mute(vec![thread.into()], false)));
        }
        for (ic, text, btn, act) in lines {
            ui.horizontal(|ui| {
                ui.add_space(72.0);
                Frame::new().fill(pal.chip).corner_radius(8.0).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(ic).font(icon_font(13.0)).color(pal.dim));
                        ui.label(crate::bidi::wt(ui, RichText::new(&text).color(pal.text)));
                        ui.add_space(6.0);
                        if ui.add(egui::Button::new(RichText::new(btn).color(pal.link).strong()).frame(false)).clicked() {
                            self.acts.push(act.clone());
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    /// Over a message from a blocked sender.
    pub fn blocked_ui(&mut self, ui: &mut egui::Ui, m: &Message) {
        let me = self.me();
        if !self.local.is_blocked(&me, &m.from.email) {
            return;
        }
        let pal = self.pal;
        ui.horizontal(|ui| {
            ui.add_space(72.0);
            Frame::new().fill(crate::theme::mix(pal.panel, pal.red, 0.12)).corner_radius(8.0).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::BLOCK).font(icon_font(13.0)).color(pal.red));
                    ui.label(crate::bidi::wt(ui, RichText::new(format!("You blocked {}. New messages from them go to Spam.", m.from.email)).color(pal.text)));
                    if ui.add(egui::Button::new(RichText::new("Unblock").color(pal.link).strong()).frame(false)).clicked() {
                        self.acts.push(Act::Block { acct: me.clone(), email: m.from.email.clone(), on: false });
                    }
                });
            });
        });
        ui.add_space(10.0);
    }

    // ------------------------------------------------------------------ dialogs

    /// The dialogs of this file (top.rs draws the frame around them).
    pub fn extra_popup(&mut self, ui: &mut egui::Ui, p: &mut Popup, keep: &mut bool) {
        let pal = self.pal;
        match p {
            // (what comes before that is a menu, see top.rs)
            Popup::Snooze { ids, pick } => {
                if let Some(until) = pick.as_mut().and_then(|pk| self.pick_ui(ui, pk, "Pick date & time", "Save", keep)) {
                    self.acts.push(Act::Snooze { ids: ids.clone(), until });
                }
            }
            Popup::Schedule { compose, pick } => match pick {
                None => {
                    ui.set_width(360.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Schedule send").font(font(18.0)).color(pal.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if crate::widgets::icon_btn(ui, icon::CLOSE, "Close", 14.0, pal.dim).clicked() {
                                *keep = false;
                            }
                        });
                    });
                    ui.label(crate::bidi::wt(ui, RichText::new(crate::sys::time_zone()).size(12.0).color(pal.dim)));
                    ui.add_space(8.0);
                    let mut times = when::schedule(chrono::Local::now());
                    let last = when::from_unix(self.s.last_scheduled);
                    if last > chrono::Local::now() && !times.iter().any(|t| t.1 == last) {
                        times.insert(0, ("Last scheduled time", last));
                    }
                    for (name, at) in times {
                        if menu_row(ui, &pal, None, name, &at.format("%b %-d, %-I:%M %p").to_string()).clicked() {
                            self.acts.push(Act::Schedule { compose: *compose, at: at.timestamp() });
                            *keep = false;
                        }
                    }
                    ui.separator();
                    if menu_row(ui, &pal, Some(icon::EVENT), "Pick date & time", "").clicked() {
                        *pick = Some(Pick::new());
                    }
                }
                Some(pk) => {
                    if let Some(at) = self.pick_ui(ui, pk, "Pick date & time", "Schedule send", keep) {
                        self.acts.push(Act::Schedule { compose: *compose, at });
                    }
                }
            },
            Popup::Filter(f) => self.filter_dialog(ui, f, keep),
            Popup::SaveTemplate { compose, name } => {
                ui.set_width(380.0);
                ui.label(RichText::new("Enter new template name").font(font(18.0)).color(pal.text));
                ui.add_space(10.0);
                // the subject is offered (as a hint, so typing doesn't add to it)
                let subject = self.composes.iter().find(|c| c.id == *compose).map(|c| c.subject.trim().to_string()).unwrap_or_default();
                let r = crate::edit::text_edit(ui, name, font(14.0), false, "template_name", |t| t.desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)).hint_text(subject.as_str()));
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                ui.add_space(14.0);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let chosen = if name.trim().is_empty() { subject.clone() } else { name.trim().to_string() };
                        if (pill(ui, "Save", None, pal.accent, pal.accent_text).clicked() || enter) && !chosen.is_empty() {
                            self.acts.push(Act::SaveTemplate { compose: *compose, name: chosen, replace: None });
                            *keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            *keep = false;
                        }
                    });
                });
            }
            Popup::SentName { acct, own, name } => {
                let given = self.idx_of(acct).map(|i| self.accts[i].info.name.clone()).unwrap_or_default();
                ui.set_width(400.0);
                ui.label(RichText::new("Send mail as").font(font(20.0)).color(pal.text));
                ui.add_space(8.0);
                ui.label(crate::bidi::wt(ui, RichText::new(format!("The name others see on mail you send from {acct}")).color(pal.dim)));
                ui.add_space(8.0);
                if !given.is_empty() {
                    crate::widgets::radio_value(ui, own, true, &given);
                }
                let mut enter = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    crate::widgets::radio_value(ui, own, false, "").tip("Another name");
                    let r = crate::edit::text_edit(ui, name, font(14.0), false, "sent_name", |t| t.desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)).hint_text("Another name"));
                    if r.has_focus() || r.changed() {
                        *own = false;
                    }
                    enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let good = *own || !name.trim().is_empty();
                        let ok = ui.add_enabled_ui(good, |ui| pill(ui, "Save changes", None, pal.accent, pal.accent_text).clicked()).inner;
                        if good && (ok || enter) {
                            self.acts.push(Act::SetSentName { acct: acct.clone(), name: if *own { String::new() } else { name.trim().to_string() } });
                            *keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            *keep = false;
                        }
                    });
                });
            }
            _ => {}
        }
    }

    /// "Pick date & time": a calendar and a time. Returns the time once it's confirmed.
    fn pick_ui(&mut self, ui: &mut egui::Ui, p: &mut Pick, title: &str, ok: &str, keep: &mut bool) -> Option<i64> {
        let pal = self.pal;
        ui.set_width(520.0);
        ui.label(RichText::new(title).font(font(18.0)).color(pal.text));
        ui.add_space(10.0);
        let today = chrono::Local::now().date_naive();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                if calendar(ui, &pal, &mut p.month, &mut p.day, Some(today)) {
                    p.date = day_text(p.day);
                }
            });
            ui.add_space(18.0);
            ui.vertical(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Date").size(12.0).color(pal.dim));
                // typed or picked: the other one follows
                let r = crate::edit::text_edit(ui, &mut p.date, font(15.0), false, "pick_date", |t| t.desired_width(130.0).margin(Margin::symmetric(8, 6)));
                match read_day(&p.date) {
                    Some(d) if d != p.day => (p.day, p.month) = (d, d),
                    Some(_) => {}
                    None => {
                        ui.painter().rect_stroke(r.rect, CornerRadius::same(4), Stroke::new(1.5, pal.red), egui::StrokeKind::Inside);
                    }
                }
                if r.lost_focus() && read_day(&p.date).is_some() {
                    p.date = day_text(p.day);
                }
                ui.add_space(10.0);
                ui.label(RichText::new("Time").size(12.0).color(pal.dim));
                time_box(ui, &pal, &mut p.text, &mut p.time);
            });
        });
        ui.add_space(14.0);
        let mut out = None;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pill(ui, ok, None, pal.accent, pal.accent_text).clicked() {
                    match p.at() {
                        Err(e) => self.acts.push(Act::Toast(e.into())),
                        Ok(at) => {
                            out = Some(at.timestamp());
                            *keep = false;
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    *keep = false;
                }
            });
        });
        out
    }

    fn filter_dialog(&mut self, ui: &mut egui::Ui, f: &mut FilterForm, keep: &mut bool) {
        let pal = self.pal;
        ui.set_width(560.0);
        let change = !f.was.is_null();
        if f.step == 0 {
            ui.label(RichText::new(if change { "Edit the filter" } else { "Create a filter" }).font(font(18.0)).color(pal.text));
            ui.label(crate::bidi::wt(ui, RichText::new(format!("For {}", f.acct)).size(12.0).color(pal.dim)));
            ui.add_space(10.0);
            let first = !std::mem::replace(&mut f.begun, true);
            let enter = crate::find::criteria_ui(ui, &pal, &self.accts, &mut self.images, &f.acct, &mut f.c, "filter", first);
            ui.add_space(8.0);
            crate::widgets::check(ui, &mut f.c.attachment, "Has attachment");
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ok = !f.c.is_empty();
                    if crate::widgets::main_btn(ui, &pal, ok, if change { "Continue" } else { "Create filter" }) || enter && ok {
                        f.step = 1;
                        self.filter_fits(f);
                    }
                    if ui.add_enabled(ok, egui::Button::new("Search")).clicked() {
                        self.acts.push(Act::Search(f.c.query()));
                        *keep = false;
                    }
                    if ui.button("Cancel").clicked() {
                        *keep = false;
                    }
                });
            });
            return;
        }
        ui.label(RichText::new("When a message is an exact match for your search criteria:").font(font(16.0)).color(pal.text));
        ui.label(crate::bidi::wt_ltr(ui, RichText::new(f.c.query()).color(pal.dim)));
        ui.add_space(10.0);
        crate::widgets::check(ui, &mut f.archive, "Skip the Inbox (Archive it)");
        crate::widgets::check(ui, &mut f.read, "Mark as read");
        crate::widgets::check(ui, &mut f.star, "Star it");
        let labels: Vec<(String, String)> = self.accts.iter().find(|a| a.info.email == f.acct).map(|a| {
            let mut v: Vec<(String, String)> = a.labels.iter().filter(|l| !l.system).map(|l| (l.id.clone(), l.name.clone())).collect();
            v.sort_by_cached_key(|l| label_order(&l.1));
            v
        }).unwrap_or_default();
        ui.horizontal(|ui| {
            let mut on = !f.label.is_empty() || f.new_label.is_some();
            // (checking it without having chosen one asks which)
            let changed = crate::widgets::check(ui, &mut on, "Apply the label:").changed();
            if changed && !on {
                f.label.clear();
                f.new_label = None;
            }
            if let Some(name) = &mut f.new_label {
                let r = crate::edit::text_edit(ui, name, font(14.0), false, "filter_new_label", |t| t.desired_width(220.0).hint_text("New label's name"));
                if ui.memory(|m| m.focused().is_none()) && name.is_empty() {
                    r.request_focus();
                }
                if crate::widgets::icon_btn(ui, icon::CLOSE, "Choose a label that's there", 13.0, pal.dim).clicked() {
                    f.new_label = None;
                }
                return;
            }
            let cur = labels.iter().find(|l| l.0 == f.label).map_or("Choose label…".to_string(), |l| l.1.clone());
            let list = egui::ComboBox::from_id_salt("filter_label").height(300.0).selected_text(cur).show_ui(ui, |ui| {
                if ui.selectable_label(false, "New label…").clicked() {
                    (f.new_label, f.label) = (Some(String::new()), String::new());
                }
                for (id, name) in &labels {
                    if ui.selectable_label(f.label == *id, name.as_str()).clicked() {
                        f.label = id.clone();
                    }
                }
            });
            if changed && on {
                egui::Popup::open_id(ui.ctx(), list.response.id.with("popup"));
            }
        });
        // (adding an address takes a confirmation by mail: that's for Gmail's own settings)
        if !f.forwards.is_empty() || !f.forward.is_empty() {
            ui.horizontal(|ui| {
                let mut on = !f.forward.is_empty();
                let changed = crate::widgets::check(ui, &mut on, "Forward it to:").changed();
                if changed && !on {
                    f.forward.clear();
                }
                let cur = if f.forward.is_empty() { "Choose an address…" } else { &f.forward };
                let list = egui::ComboBox::from_id_salt("filter_forward").selected_text(cur).show_ui(ui, |ui| {
                    for a in &f.forwards {
                        if ui.selectable_label(f.forward == *a, a.as_str()).clicked() {
                            f.forward = a.clone();
                        }
                    }
                });
                if changed && on {
                    egui::Popup::open_id(ui.ctx(), list.response.id.with("popup"));
                }
            });
        }
        crate::widgets::check(ui, &mut f.trash, "Delete it");
        crate::widgets::check(ui, &mut f.never_spam, "Never send it to Spam");
        let (mut always, mut never) = (f.important == 1, f.important == 2);
        if crate::widgets::check(ui, &mut always, "Always mark it as important").changed() {
            f.important = if always { 1 } else { 0 };
        }
        if crate::widgets::check(ui, &mut never, "Never mark it as important").changed() {
            f.important = if never { 2 } else { 0 };
        }
        ui.horizontal(|ui| {
            let mut on = !f.category.is_empty();
            let changed = crate::widgets::check(ui, &mut on, "Categorize as:").changed();
            if changed && !on {
                f.category.clear();
            }
            let cats = [(CAT_PERSONAL, "Primary"), (CAT_SOCIAL, "Social"), (CAT_UPDATES, "Updates"), (CAT_FORUMS, "Forums"), (CAT_PROMOTIONS, "Promotions")];
            let cur = cats.iter().find(|c| c.0 == f.category).map_or("Choose category…", |c| c.1);
            let list = egui::ComboBox::from_id_salt("filter_cat").selected_text(cur).show_ui(ui, |ui| {
                for (id, name) in cats {
                    if ui.selectable_label(f.category == id, name).clicked() {
                        f.category = id.into();
                    }
                }
            });
            if changed && on {
                egui::Popup::open_id(ui.ctx(), list.response.id.with("popup"));
            }
        });
        ui.add_space(6.0);
        crate::widgets::hline(ui, pal.line);
        ui.add_space(6.0);
        let which = match f.found {
            None => "matching conversations".to_string(),
            Some((1, false)) => "1 matching conversation".into(),
            Some((n, more)) => format!("{}{} matching conversations", if more { "more than " } else { "" }, crate::widgets::thousands(n)),
        };
        crate::widgets::check(ui, &mut f.apply_existing, &format!("Also apply filter to {which}."));
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (add, remove) = f.changes();
                let ok = !add.is_empty() || !remove.is_empty() || !f.forward.is_empty();
                if crate::widgets::main_btn(ui, &pal, ok, if change { "Update filter" } else { "Create filter" }) {
                    self.acts.push(Act::CreateFilter(Box::new(f.clone())));
                    *keep = false;
                }
                if ui.button("Back").clicked() {
                    f.step = 0;
                }
                if ui.button("Cancel").clicked() {
                    *keep = false;
                }
            });
        });
    }

    // ------------------------------------------------------------------ settings

    /// Settings > Filters and Blocked Addresses.
    pub fn filters_tab(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let me = self.me();
        if me.is_empty() {
            return;
        }
        if !self.filters.contains_key(&me) {
            self.acts.push(Act::LoadFilters(me.clone()));
            self.filters.insert(me.clone(), None);
        }
        ui.label(crate::bidi::wt(ui, RichText::new(format!("The following filters are applied to all incoming mail of {me}:")).strong().color(pal.text)));
        ui.add_space(10.0);
        let labels = self.acct().map(|a| a.labels.clone()).unwrap_or_default();
        match self.filters.get(&me).cloned().flatten() {
            None => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(pal.accent));
                    ui.label(RichText::new("Loading…").color(pal.dim));
                });
            }
            Some(Err(e)) => {
                ui.label(crate::bidi::wt(ui, RichText::new(format!("Couldn't load the filters. {}", crate::sending::plain(&e))).color(pal.red)));
                if crate::widgets::link(ui, &pal, None, "Try again").clicked() {
                    self.acts.push(Act::LoadFilters(me.clone()));
                }
            }
            Some(Ok(list)) if list.is_empty() => {
                ui.label(RichText::new("You have no filters.").color(pal.dim));
            }
            Some(Ok(list)) => {
                for f in list {
                    let (m, d) = describe_filter(&f, &labels);
                    let id = f["id"].as_str().unwrap_or("").to_string();
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(640.0f32.min(ui.available_width() - 110.0));
                            ui.label(crate::bidi::wt(ui, RichText::new(format!("Matches: {m}")).color(pal.text)));
                            ui.label(crate::bidi::wt(ui, RichText::new(format!("Do this: {d}")).color(pal.dim)));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 20.0;
                            if crate::widgets::link(ui, &pal, None, "delete").clicked() {
                                self.popup = Some(Popup::Confirm { title: "", text: format!("Delete this filter?\n\n{m}"), ok: "OK".into(), act: Act::DeleteFilter { acct: me.clone(), id: id.clone() } });
                            }
                            if crate::widgets::link(ui, &pal, None, "edit").clicked() {
                                self.popup = Some(Popup::Filter(Box::new(FilterForm::from_json(&me, &f))));
                            }
                        });
                    });
                    ui.add_space(8.0);
                    crate::widgets::hline(ui, pal.line);
                    ui.add_space(8.0);
                }
            }
        }
        ui.add_space(8.0);
        if crate::widgets::link(ui, &pal, None, "Create a new filter").clicked() {
            self.popup = Some(Popup::Filter(Box::new(FilterForm { acct: me.clone(), ..Default::default() })));
        }
        ui.label(RichText::new("Changing filters asks for one more permission the first time: sign in to the account again when asked.").size(12.0).color(pal.faint));
        ui.add_space(24.0);
        crate::widgets::hline(ui, pal.line);
        ui.add_space(16.0);
        ui.label(RichText::new("The following email addresses are blocked. Messages from these addresses will appear in Spam:").strong().color(pal.text));
        ui.add_space(8.0);
        let blocked: Vec<String> = self.local.blocked.iter().filter(|b| b.0 == me).map(|b| b.1.clone()).collect();
        if blocked.is_empty() {
            ui.label(RichText::new("You currently have no blocked addresses.").color(pal.dim));
        }
        for b in blocked {
            ui.horizontal(|ui| {
                ui.label(crate::bidi::wt_ltr(ui, RichText::new(&b).color(pal.text)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if crate::widgets::link(ui, &pal, None, "unblock").clicked() {
                        self.acts.push(Act::Block { acct: me.clone(), email: b.clone(), on: false });
                    }
                });
            });
            ui.add_space(4.0);
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Blocking works while this PC is on: gmail-rs's helper moves their new mail to Spam.").size(12.0).color(pal.faint));
    }

    /// Settings > General > Vacation responder.
    pub fn vacation_row(&mut self, ui: &mut egui::Ui) {
        let me = self.me();
        if me.is_empty() {
            return;
        }
        if self.vacation.as_ref().is_none_or(|v| v.acct != me) {
            self.acts.push(Act::LoadVacation(me.clone()));
            self.vacation = Some(Vacation::new(&me));
        }
        let Some(mut v) = self.vacation.clone() else { return };
        let before = v.clone();
        let pal = self.pal;
        let mut save = false;
        let mut again = false;
        self.row(ui, "Vacation responder:", |ui| {
            if v.loading {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(pal.accent));
                    ui.label(RichText::new("Loading…").color(pal.dim));
                });
                return;
            }
            if let Some(e) = &v.error {
                // (without what's there now, saving would overwrite it)
                ui.label(crate::bidi::wt(ui, RichText::new(format!("Couldn't load it. {}", crate::sending::plain(e))).color(pal.red)));
                again = crate::widgets::link(ui, &pal, None, "Try again").clicked();
                return;
            }
            ui.label(RichText::new("Sends an automated reply to incoming messages. If a contact sends you several messages, this automated reply will be sent at most once every 4 days.").size(12.0).color(pal.dim));
            crate::widgets::radio_value(ui, &mut v.on, false, "Vacation responder off");
            crate::widgets::radio_value(ui, &mut v.on, true, "Vacation responder on");
            ui.add_enabled_ui(v.on, |ui| {
                ui.add_space(6.0);
                // (in a narrow window the last day goes under the first)
                let narrow = ui.available_width() < 420.0;
                let last = |ui: &mut egui::Ui, on: &mut bool, end: &mut NaiveDate| {
                    crate::widgets::check(ui, on, "Last day:");
                    ui.add_enabled_ui(*on, |ui| date_button(ui, "vac_end", end, &pal));
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("First day:").color(pal.dim));
                    date_button(ui, "vac_start", &mut v.start, &pal);
                    if !narrow {
                        ui.add_space(16.0);
                        last(ui, &mut v.has_end, &mut v.end);
                    }
                });
                if narrow {
                    ui.horizontal(|ui| last(ui, &mut v.has_end, &mut v.end));
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Subject:").color(pal.dim));
                let w = ui.available_width().min(460.0);
                crate::edit::text_edit(ui, &mut v.subject, font(14.0), false, "vac_subject", |t| t.desired_width(w));
                ui.label(RichText::new("Message:").color(pal.dim));
                crate::edit::text_edit(ui, &mut v.body, font(14.0), true, "vac_body", |t| t.desired_width(w).desired_rows(5));
                crate::widgets::check(ui, &mut v.contacts_only, "Only send a response to people in my Contacts");
                if let Some(dom) = me.split('@').nth(1).filter(|d| !d.eq_ignore_ascii_case("gmail.com") && !d.eq_ignore_ascii_case("googlemail.com")) {
                    crate::widgets::check(ui, &mut v.domain_only, &format!("Only send a response to people in {dom}"));
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!v.saving, |ui| save = crate::widgets::outline(ui, if v.saving { "Saving…" } else { "Save changes" }, None, pal.faint, pal.text).clicked());
                ui.add_space(4.0);
                ui.add(egui::Label::new(crate::bidi::wt(ui, RichText::new(format!("For {me}. Changing it asks for one more permission the first time.")).size(12.0).color(pal.faint))).wrap());
            });
        });
        if again {
            self.acts.push(Act::LoadVacation(me.clone()));
        }
        if save {
            self.acts.push(Act::SaveVacation(Box::new(v.clone())));
        }
        if v != before {
            self.vacation = Some(v);
        }
    }
}

/// A message time on this PC's clock.
pub fn local_time(ms: i64) -> chrono::DateTime<chrono::Local> {
    chrono::Local.timestamp_millis_opt(ms).single().unwrap_or_else(chrono::Local::now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_body() {
        let f = FilterForm { c: Criteria { from: "a@b.com".into(), subject: "big news".into(), ..Default::default() }, archive: true, star: true, ..Default::default() };
        assert_eq!(f.c.query(), "from:a@b.com subject:(big news)");
        let b = f.body();
        assert_eq!(b["criteria"]["from"], "a@b.com");
        assert_eq!(b["action"]["removeLabelIds"][0], INBOX);
        assert_eq!(b["action"]["addLabelIds"][0], STARRED);
        let (m, d) = describe_filter(&b, &[]);
        assert_eq!(m, "from:(a@b.com) subject:(big news)");
        assert_eq!(d, "Skip Inbox, Star it");
        assert!(b["criteria"].get("size").is_none() && b["action"].get("forward").is_none());
    }

    #[test]
    fn times_as_people_write_them() {
        for (s, t) in [("8:05 PM", (20, 5)), ("8pm", (20, 0)), ("20:05", (20, 5)), ("2005", (20, 5)), ("8", (8, 0)), ("830", (8, 30)), ("12 am", (0, 0)), ("12:30 p.m.", (12, 30)), (" 0:15 ", (0, 15)), ("9.45", (9, 45))] {
            assert_eq!(read_time(s), Some(t), "{s}");
        }
        for s in ["", "x", "25:00", "8:5", "13 pm", "0 am", "8:75", "8 o'clock", "12345", ":", "noon"] {
            assert_eq!(read_time(s), None, "{s}");
        }
    }

    #[test]
    fn a_filter_that_is_there() {
        let v = json!({ "id": "f1", "criteria": { "from": "a@b.com", "query": "big", "size": 5000000, "sizeComparison": "larger" }, "action": { "addLabelIds": ["Label_3", IMPORTANT, CAT_UPDATES], "removeLabelIds": [UNREAD], "forward": "c@d.com" } });
        let mut f = FilterForm::from_json("me@x", &v);
        assert_eq!((f.c.from.as_str(), f.c.words.as_str(), f.label.as_str(), f.category.as_str(), f.important, f.read, f.archive), ("a@b.com", "big", "Label_3", CAT_UPDATES, 1, true, false));
        assert_eq!(f.c.query(), "from:a@b.com big larger:5000000");
        assert_eq!(describe_filter(&v, &[]).0, "from:(a@b.com) big larger:5000000");
        f.c.subject = "x".into();
        f.read = false;
        let b = f.body();
        // the size, and what the form doesn't show
        assert_eq!((b["criteria"]["size"].as_i64(), b["criteria"]["subject"].as_str(), b["action"]["forward"].as_str()), (Some(5000000), Some("x"), Some("c@d.com")));
        assert_eq!(b["action"]["removeLabelIds"].as_array().map(|a| a.len()), Some(0));
        assert!(b.get("id").is_none());
    }

    #[test]
    fn vacation_round_trip() {
        let mut v = Vacation::new("me@x");
        v.on = true;
        v.subject = "Away".into();
        v.has_end = true;
        let j = v.body();
        let back = Vacation::from_json("me@x", &j);
        assert!(back.on && back.has_end);
        assert_eq!(back.subject, "Away");
        assert_eq!(back.start, v.start);
        assert_eq!(back.end, v.end);
        // saved again without a change it's the same
        assert_eq!(back.body(), j);
        assert!(is_away(&j));
        let mut early = v.clone();
        early.start += chrono::Duration::days(2);
        assert!(!is_away(&early.body()));
    }

    #[test]
    fn vacation_keeps_what_it_does_not_show() {
        let day = |n: i64| (chrono::Local::now() + chrono::Duration::days(n)).timestamp_millis().to_string();
        let was = json!({ "enableAutoReply": true, "responseSubject": "Away", "responseBodyHtml": "<div>I'm <b>away</b>.</div>", "restrictToContacts": false, "restrictToDomain": true, "startTime": day(-3), "endTime": day(3) });
        let mut v = Vacation::from_json("me@x", &was);
        assert_eq!(v.body, "I'm away.");
        assert_eq!(v.body(), was);
        // turned off: only that changes
        v.on = false;
        let mut off = was.clone();
        off["enableAutoReply"] = json!(false);
        assert_eq!(v.body(), off);
        // another text: it's plain now, and there's only one
        v.body = "Back soon".into();
        let b = v.body();
        assert_eq!((b["responseBodyPlainText"].as_str(), b.get("responseBodyHtml")), (Some("Back soon"), None));
        // no last day any more
        v.has_end = false;
        assert!(v.body().get("endTime").is_none());
        // one that's over: the next one starts today, without a last day
        let old = json!({ "enableAutoReply": false, "responseSubject": "Away", "responseBodyPlainText": "x", "startTime": day(-30), "endTime": day(-20) });
        let v = Vacation::from_json("me@x", &old);
        assert_eq!((v.start, v.has_end), (chrono::Local::now().date_naive(), false));
        assert!(v.body().get("endTime").is_none() && v.body()["startTime"] != old["startTime"]);
        // Gmail's own last day is the midnight after it
        let last = chrono::Local.from_local_datetime(&(chrono::Local::now().date_naive() + chrono::Duration::days(5)).and_hms_opt(0, 0, 0).unwrap()).unwrap();
        let v = Vacation::from_json("me@x", &json!({ "enableAutoReply": true, "endTime": last.timestamp_millis().to_string() }));
        assert_eq!(v.end, chrono::Local::now().date_naive() + chrono::Duration::days(4));
    }
}
