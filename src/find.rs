//! Searching, as in Gmail: the search box with the list under it, the search options, and the
//! chips over what was found.

use crate::app::{Act, App, Popup};
use crate::bidi::Tip;
use crate::edit::text_edit;
use crate::images::Images;
use crate::mail::{Account, Folder};
use crate::model::*;
use crate::people;
use crate::theme::{Pal, font, icon, icon_font};
use crate::widgets::{avatar, filter_chip, icon_at, icon_btn, lit, menu_item, menu_line, menu_row, menu_rows, triangle};
use chrono::{Days, Months, NaiveDate, TimeZone};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers, Order, Popup as Menu, PopupCloseBehavior, Rect, Response, Sense, pos2, vec2};

/// (name, as a search has it, bytes)
const UNITS: [(&str, &str, u64); 3] = [("MB", "M", 1 << 20), ("KB", "K", 1 << 10), ("Bytes", "", 1)];

/// "Date within" ... of a day: (name, days, months)
const WITHIN: [(&str, u64, u32); 8] = [("1 day", 1, 0), ("3 days", 3, 0), ("1 week", 7, 0), ("2 weeks", 14, 0), ("1 month", 0, 1), ("2 months", 0, 2), ("6 months", 0, 6), ("1 year", 0, 12)];

/// Where to look, in the order Gmail has them; an empty name is a line.
const PLACES: [(&str, &str); 17] = [
    ("All Mail", ""),
    ("Inbox", "in:inbox"),
    ("Starred", "is:starred"),
    ("Sent Mail", "in:sent"),
    ("Drafts", "in:drafts"),
    ("Spam", "in:spam"),
    ("Trash", "in:trash"),
    ("", ""),
    ("Mail & Spam & Trash", "in:anywhere"),
    ("", ""),
    ("Read Mail", "is:read"),
    ("Unread Mail", "is:unread"),
    ("", ""),
    ("Social", "category:social"),
    ("Updates", "category:updates"),
    ("Forums", "category:forums"),
    ("Promotions", "category:promotions"),
];

/// What can come after an operator, for the list under the box.
const WORDS: [(&str, &[&str]); 7] = [
    ("in", &["inbox", "sent", "drafts", "snoozed", "scheduled", "spam", "trash", "anywhere"]),
    ("is", &["unread", "read", "starred", "important", "snoozed", "muted"]),
    ("has", &["attachment", "drive", "document", "spreadsheet", "presentation", "youtube", "userlabels", "nouserlabels"]),
    ("category", &["primary", "social", "promotions", "updates", "forums"]),
    ("filename", &["pdf", "jpg", "png", "docx", "xlsx", "pptx", "zip", "ics"]),
    ("newer_than", &["1d", "7d", "1m", "6m", "1y"]),
    ("older_than", &["1d", "7d", "1m", "6m", "1y"]),
];

/// Kinds of files, for the "Has attachment" chip.
const KINDS: [(&str, &str, &str); 7] = [
    ("Any attachment", icon::ATTACH, "has:attachment"),
    ("PDFs", icon::FILE_PDF, "filename:pdf"),
    ("Documents", icon::FILE_TEXT, "{filename:doc filename:docx filename:odt filename:rtf filename:txt has:document}"),
    ("Spreadsheets", icon::FILE_TABLE, "{filename:xls filename:xlsx filename:csv filename:ods has:spreadsheet}"),
    ("Presentations", icon::FILE_SLIDES, "{filename:ppt filename:pptx filename:odp has:presentation}"),
    ("Images", icon::FILE_PICTURE, "{filename:jpg filename:jpeg filename:png filename:gif filename:webp filename:heic}"),
    ("Videos", icon::FILE_VIDEO, "{filename:mp4 filename:mov filename:avi filename:mkv filename:webm}"),
];

const TIMES: [(&str, &str); 7] = [
    ("Last 7 days", "newer_than:7d"),
    ("Last 30 days", "newer_than:30d"),
    ("Last year", "newer_than:1y"),
    ("Older than a week", "older_than:7d"),
    ("Older than a month", "older_than:1m"),
    ("Older than 6 months", "older_than:6m"),
    ("Older than a year", "older_than:1y"),
];

// ---------------------------------------------------------------------- the text of a search

/// A search, cut at its spaces. What's in quotes or brackets stays in one piece.
pub fn tokens(q: &str) -> Vec<String> {
    let (mut out, mut now, mut depth, mut quoted) = (vec![], String::new(), 0, false);
    for c in q.chars() {
        match c {
            '"' => quoted = !quoted,
            '(' | '{' if !quoted => depth += 1,
            ')' | '}' if !quoted && depth > 0 => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth == 0 && !quoted {
            if !now.is_empty() {
                out.push(std::mem::take(&mut now));
            }
        } else {
            now.push(c);
        }
    }
    if !now.trim().is_empty() {
        out.push(now);
    }
    out
}

/// What an operator is given: "ron cohen" in `from:(ron cohen)`.
fn value<'a>(token: &'a str, op: &str) -> Option<&'a str> {
    let (k, v) = token.split_once(':')?;
    let v = v.strip_prefix('(').and_then(|x| x.strip_suffix(')')).unwrap_or(v).trim();
    (k.eq_ignore_ascii_case(op) && !v.is_empty()).then_some(v)
}

/// An operator with what it's given; several words need brackets.
fn term(op: &str, v: &str) -> String {
    let v = v.trim();
    if v.contains(char::is_whitespace) { format!("{op}:({v})") } else { format!("{op}:{v}") }
}

/// The search without some of its parts, and with something else at its end.
fn edited(q: &str, drop: impl Fn(&str) -> bool, add: &str) -> String {
    let mut v: Vec<String> = tokens(q).into_iter().filter(|t| !drop(t)).collect();
    v.extend((!add.is_empty()).then(|| add.to_string()));
    v.join(" ")
}

/// Whether it says when a mail has to be from.
fn is_time(t: &str) -> bool {
    ["newer_than", "older_than", "after", "before", "newer", "older"].iter().any(|op| value(t, op).is_some())
}

fn is_file(t: &str) -> bool {
    t.eq_ignore_ascii_case("has:attachment") || KINDS.iter().any(|k| k.2 == t)
}

/// A label the way a search names it: "Work/Big clients" is `label:work-big-clients`.
fn label_term(name: &str) -> String {
    let v: String = name.to_lowercase().chars().map(|c| if c.is_whitespace() || "/()&|\"{}:".contains(c) { '-' } else { c }).collect();
    format!("label:{v}")
}

/// What Gmail has in the search box while a folder is shown.
pub fn text_of(f: &Folder, labels: &[Label]) -> String {
    let id = match f {
        Folder::Search(q) | Folder::Unified(q) => return q.clone(),
        Folder::Inbox | Folder::Tab(_) | Folder::All => return String::new(),
        Folder::Label(id) => id.as_str(),
    };
    match id {
        STARRED => "is:starred".into(),
        IMPORTANT => "is:important".into(),
        SENT => "in:sent".into(),
        DRAFT => "in:drafts".into(),
        SPAM => "in:spam".into(),
        TRASH => "in:trash".into(),
        SNOOZED => "in:snoozed".into(),
        SCHEDULED => "in:scheduled".into(),
        _ => match id.strip_prefix("CATEGORY_") {
            Some(c) => format!("category:{}", c.to_lowercase().replace("personal", "primary")),
            None => labels.iter().find(|l| l.id == id).map(|l| label_term(&l.name)).unwrap_or_default(),
        },
    }
}

/// The folder a search says no more than: "in:sent" is Sent itself, not a search.
pub fn folder_of(q: &str, labels: &[Label]) -> Option<Folder> {
    let q = q.trim();
    let of = |id: &str| Folder::Label(id.to_string());
    let system = [STARRED, IMPORTANT, SENT, DRAFT, SPAM, TRASH, SNOOZED, SCHEDULED].into_iter().map(of);
    let own: Vec<&Label> = labels.iter().filter(|l| !l.system && label_term(&l.name).eq_ignore_ascii_case(q)).collect();
    // (two labels can look the same in a search: then it's a search)
    if own.len() == 1 {
        return Some(of(&own[0].id));
    }
    system.into_iter().find(|f| text_of(f, &[]).eq_ignore_ascii_case(q))
}

/// A day as people write it: "2026/3/5", "3/5/2026" (the month first, as in Gmail), "5.3.2026",
/// "Mar 5, 2026", "today", "yesterday".
pub fn read_day(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    let today = chrono::Local::now().date_naive();
    match s.to_lowercase().as_str() {
        "today" => return Some(today),
        "yesterday" => return today.pred_opt(),
        _ => {}
    }
    let clean = s.replace(',', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    ["%Y/%m/%d", "%Y-%m-%d", "%m/%d/%Y", "%d.%m.%Y", "%B %d %Y", "%d %B %Y", "%m/%d/%y"].iter().find_map(|f| NaiveDate::parse_from_str(&clean, f).ok().filter(|d| (1970..2200).contains(&chrono::Datelike::year(d))))
}

pub fn day_text(d: NaiveDate) -> String {
    d.format("%b %-d, %Y").to_string()
}

/// The search as Gmail's API needs it: there a day begins at midnight in California, so days are
/// given as the very second they begin here.
pub fn for_gmail(q: &str) -> String {
    let second = |v: &str| -> Option<i64> {
        let d = ["%Y/%m/%d", "%Y-%m-%d", "%m/%d/%Y"].iter().find_map(|f| NaiveDate::parse_from_str(v, f).ok())?;
        // (a day that begins with the clocks going forward has no midnight)
        (0..4).find_map(|h| chrono::Local.from_local_datetime(&d.and_hms_opt(h, 0, 0)?).earliest()).map(|t| t.timestamp())
    };
    let one = |t: &str| -> Option<String> {
        let (minus, t) = t.strip_prefix('-').map_or(("", t), |t| ("-", t));
        let (op, v) = t.split_once(':')?;
        let op = op.to_lowercase();
        matches!(op.as_str(), "after" | "before" | "newer" | "older").then(|| second(v)).flatten().map(|s| format!("{minus}{op}:{s}"))
    };
    // (piece by piece, so that everything else stays as it is, spaces and all)
    let mut out = String::new();
    let mut word = String::new();
    for c in q.chars().chain([' ']) {
        if c.is_whitespace() || "(){}".contains(c) {
            out += &one(&word).unwrap_or_else(|| word.clone());
            word.clear();
            out.push(c);
        } else {
            word.push(c);
        }
    }
    out.pop();
    out
}

// ---------------------------------------------------------------------- the form

/// What Gmail's search options and its filter form have in common.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Criteria {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub words: String,
    pub without: String,
    pub attachment: bool,
    /// "greater than" (or "less than") this many [`UNITS`]; nothing typed: any size
    pub smaller: bool,
    pub size: String,
    pub unit: usize,
}

impl Criteria {
    pub fn is_empty(&self) -> bool {
        [&self.from, &self.to, &self.subject, &self.words, &self.without].iter().all(|s| s.trim().is_empty()) && !self.attachment && self.bytes().is_none()
    }

    pub fn bytes(&self) -> Option<u64> {
        let n = self.size.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0)?;
        Some((n * UNITS[self.unit].2 as f64).round() as u64).filter(|n| *n > 0)
    }

    pub fn set_bytes(&mut self, n: u64, smaller: bool) {
        self.smaller = smaller;
        self.unit = UNITS.iter().position(|u| n % u.2 == 0).unwrap_or(2);
        self.size = (n / UNITS[self.unit].2).to_string();
    }

    pub fn query(&self) -> String {
        let mut q: Vec<String> = [("from", &self.from), ("to", &self.to), ("subject", &self.subject)].iter().filter(|x| !x.1.trim().is_empty()).map(|(op, v)| term(op, v)).collect();
        if !self.words.trim().is_empty() {
            q.push(self.words.trim().into());
        }
        if !self.without.trim().is_empty() {
            q.push(format!("-{{{}}}", self.without.trim()));
        }
        if self.attachment {
            q.push("has:attachment".into());
        }
        if let Some(n) = self.bytes() {
            let than = if self.smaller { "smaller" } else { "larger" };
            let u = UNITS.iter().find(|u| n % u.2 == 0).unwrap();
            q.push(format!("{than}:{}{}", n / u.2, u.1));
        }
        q.join(" ")
    }

    /// Takes a part of a search into the form. False: there's no place for it.
    fn take(&mut self, t: &str) -> bool {
        for (op, f) in [("from", &mut self.from), ("to", &mut self.to), ("subject", &mut self.subject)] {
            if let Some(v) = value(t, op).filter(|_| f.is_empty()) {
                *f = v.into();
                return true;
            }
        }
        if let Some(v) = t.strip_prefix("-{").and_then(|t| t.strip_suffix('}')).filter(|_| self.without.is_empty()) {
            self.without = v.trim().into();
            return true;
        }
        if t.eq_ignore_ascii_case("has:attachment") {
            self.attachment = true;
            return true;
        }
        for (op, smaller) in [("larger", false), ("larger_than", false), ("size", false), ("smaller", true), ("smaller_than", true)] {
            let Some(v) = value(t, op).filter(|_| self.size.is_empty()) else { continue };
            let v = v.to_uppercase();
            let v = v.strip_suffix('B').unwrap_or(&v);
            let (n, unit) = v.strip_suffix('M').map(|n| (n, 1u64 << 20)).or_else(|| v.strip_suffix('K').map(|n| (n, 1 << 10))).unwrap_or((v, 1));
            if let Ok(n) = n.parse::<u64>() {
                self.set_bytes(n * unit, smaller);
                return true;
            }
        }
        false
    }
}

/// The search options under the box.
#[derive(Clone, Default)]
pub struct Options {
    pub c: Criteria,
    /// "Date within" this ([`WITHIN`]) of a day; nothing typed: any time
    pub within: usize,
    pub day: String,
    /// where to look, as a search has it; nothing: All Mail
    pub place: String,
    /// the frame they were opened in
    born: u64,
}

/// The first day of "within ... of" a day, and the day after its last one.
fn range(within: usize, day: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let (_, d, m) = WITHIN[within];
    Some(if m > 0 { (day.checked_sub_months(Months::new(m))?, day.checked_add_months(Months::new(m))?.succ_opt()?) } else { (day.checked_sub_days(Days::new(d))?, day.checked_add_days(Days::new(d + 1))?) })
}

impl Options {
    /// The form for a search that's there already.
    pub fn read(q: &str) -> Options {
        let mut o = Options::default();
        let toks = tokens(q);
        // (what "OR" is between can't be taken apart)
        if toks.iter().any(|t| matches!(t.as_str(), "OR" | "AND" | "|" | "AROUND")) {
            o.c.words = q.trim().into();
            return o;
        }
        let mut rest = vec![];
        for t in toks {
            let low = t.to_lowercase();
            if o.c.take(&t) {
            } else if o.place.is_empty() && (PLACES.iter().any(|p| !p.1.is_empty() && p.1 == low) || low.starts_with("label:")) {
                o.place = low;
            } else {
                rest.push(t);
            }
        }
        let date = |op: &str| rest.iter().find_map(|t| value(t, op)).and_then(read_day);
        if let (Some(a), Some(b)) = (date("after"), date("before")) {
            let hit = (0..WITHIN.len()).find_map(|w| {
                let (_, d, m) = WITHIN[w];
                let day = if m > 0 { a.checked_add_months(Months::new(m)) } else { a.checked_add_days(Days::new(d)) };
                day.filter(|day| range(w, *day) == Some((a, b))).map(|day| (w, day))
            });
            if let Some((w, day)) = hit {
                (o.within, o.day) = (w, day_text(day));
                rest.retain(|t| value(t, "after").is_none() && value(t, "before").is_none());
            }
        }
        o.c.words = rest.join(" ");
        o
    }

    pub fn query(&self) -> String {
        let mut q = vec![self.c.query()];
        if let Some((a, b)) = read_day(&self.day).and_then(|d| range(self.within, d)) {
            q.push(format!("after:{} before:{}", a.format("%Y/%-m/%-d"), b.format("%Y/%-m/%-d")));
        }
        q.push(self.place.clone());
        q.retain(|s| !s.is_empty());
        q.join(" ")
    }
}

// ---------------------------------------------------------------------- the list under the box

#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    /// searched for before
    Recent(String),
    /// what an operator could be given: its icon, how it's shown, and the whole search with it
    Term(&'static str, String, String),
    /// someone, and the search for their mail
    Person(Address, String),
    /// a conversation that's loaded here
    Talk { id: String, subject: String, who: String, date: i64, file: bool },
    /// whatever Gmail finds
    All(String),
}

impl Hit {
    /// What's searched for when it's picked.
    fn search(&self) -> Option<&str> {
        match self {
            Hit::Recent(q) | Hit::Term(_, _, q) | Hit::Person(_, q) | Hit::All(q) => Some(q),
            Hit::Talk { .. } => None,
        }
    }
}

/// The state of all this.
#[derive(Default)]
pub struct Find {
    /// the list under the box is open
    pub open: bool,
    /// the row the arrows are at
    pub pick: Option<usize>,
    /// where the box and the list are
    at: Option<Rect>,
    list: Option<Rect>,
    /// the list, and what it was made for (text, account, when)
    hits: (String, usize, f64, Vec<Hit>),
    pub options: Option<Options>,
    /// what's typed in the menu of the "From" or "To" chip
    who: String,
    /// "Custom range": the first and the last day, and which of them the calendar is for
    custom: Option<(String, String, bool)>,
}

/// The conversations among `rows` with all these words in the subject, the text or a name.
fn talks<'a>(rows: impl Iterator<Item = &'a ThreadSummary>, q: &str, n: usize) -> Vec<Hit> {
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(|w| w.trim_matches('"').to_string()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() || q.chars().count() < 2 {
        return vec![];
    }
    let mut found: Vec<&ThreadSummary> = vec![];
    for t in rows {
        let away = t.messages.iter().all(|m| m.labels.iter().any(|l| l == TRASH || l == SPAM));
        if away || found.iter().any(|f| f.id == t.id) {
            continue;
        }
        let mut all = format!("{}\n{}", t.subject, t.snippet).to_lowercase();
        for m in &t.messages {
            all += &format!("\n{} {} {} {}", m.from_name, m.from_email, m.to, m.snippet).to_lowercase();
        }
        if words.iter().all(|w| all.contains(w.as_str())) {
            found.push(t);
        }
    }
    found.sort_by_key(|t| std::cmp::Reverse(t.date()));
    let who = |t: &ThreadSummary| {
        let mut v: Vec<String> = vec![];
        for m in &t.messages {
            let name = if m.labels.iter().any(|l| l == SENT) { "me".to_string() } else if m.from_name.is_empty() { m.from_email.clone() } else { m.from_name.clone() };
            if !v.contains(&name) {
                v.push(name);
            }
        }
        v.join(", ")
    };
    found.into_iter().take(n).map(|t| Hit::Talk { id: t.id.clone(), subject: if t.subject.is_empty() { "(no subject)".into() } else { t.subject.clone() }, who: who(t), date: t.date(), file: t.attachment }).collect()
}

impl App {
    pub(crate) fn labels_here(&self) -> &[Label] {
        self.acct().map_or(&[], |a| &a.labels)
    }

    /// The box says where one is, as in Gmail ("in:sent"). With a space, so one can write on.
    pub fn name_folder(&mut self) {
        let t = text_of(&self.folder, self.labels_here());
        self.search = if t.is_empty() || self.folder.searched().is_some() { t } else { t + " " };
    }

    pub fn open_options(&mut self, q: &str, ctx: &egui::Context) {
        self.find.open = false;
        self.find.options = Some(Options { born: ctx.cumulative_frame_nr(), ..Options::read(q) });
        ctx.memory_mut(|m| m.surrender_focus(Id::new("search_box")));
    }

    /// What the list under the box offers for what's typed.
    fn hits(&self) -> Vec<Hit> {
        let typed = self.search.trim_start();
        let q = typed.trim();
        if q.is_empty() || q == text_of(&self.folder, self.labels_here()) && self.folder.searched().is_none() {
            return self.s.recent_searches.iter().take(8).cloned().map(Hit::Recent).collect();
        }
        let toks = tokens(typed);
        let last = if typed.ends_with(char::is_whitespace) { "" } else { toks.last().map_or("", |t| t.as_str()) };
        let head = &typed[..typed.len() - last.len()];
        let mut out = self.terms(head, last);
        if out.is_empty() {
            let low = q.to_lowercase();
            out.extend(self.s.recent_searches.iter().filter(|r| r.to_lowercase().contains(&low) && r.to_lowercase() != low).take(3).cloned().map(Hit::Recent));
            if q.chars().count() >= 2 && !q.contains(':') {
                let accts = if self.folder.is_unified() { &self.accts[..] } else { self.accts.get(self.cur..=self.cur).unwrap_or(&[]) };
                out.extend(people::suggest(accts, &self.me(), q, &[]).into_iter().take(4).map(|a| {
                    let q = format!("from:{}", a.email);
                    Hit::Person(a, q)
                }));
                out.extend(talks(accts.iter().flat_map(|a| a.lists.values().flat_map(|l| l.threads.iter())), q, 5));
            }
        }
        out.push(Hit::All(q.into()));
        out
    }

    /// `head` is what's before the operator `last`, which is still being typed.
    fn terms(&self, head: &str, last: &str) -> Vec<Hit> {
        let (minus, last) = last.strip_prefix('-').map_or(("", last), |l| ("-", l));
        let Some((op, v)) = last.split_once(':') else { return vec![] };
        let (op, v) = (op.to_lowercase(), v.trim_start_matches(['(', '"']).to_lowercase());
        let hit = |i: &'static str, name: String, t: String| Hit::Term(i, name, format!("{head}{minus}{t}"));
        match op.as_str() {
            "label" | "l" => {
                let mut v: Vec<&Label> = self.labels_here().iter().filter(|l| !l.system && (l.name.to_lowercase().contains(&v) || label_term(&l.name).contains(&format!(":{v}")))).collect();
                v.sort_by_key(|l| (!label_term(&l.name)[6..].starts_with(&last[op.len() + 1..].to_lowercase()), l.name.to_lowercase()));
                v.into_iter().take(8).map(|l| hit(icon::LABEL, l.name.clone(), label_term(&l.name))).collect()
            }
            "from" | "to" | "cc" | "bcc" => people::suggest(&self.accts, &self.me(), &v, &[])
                .into_iter()
                .take(6)
                .map(|a| {
                    let q = format!("{head}{minus}{op}:{}", a.email);
                    Hit::Person(a, q)
                })
                .collect(),
            _ => WORDS.iter().filter(|w| w.0 == op).flat_map(|w| w.1).filter(|w| w.starts_with(&v) && **w != v).map(|w| hit(icon::SEARCH, format!("{op}:{w}"), format!("{op}:{w}"))).collect(),
        }
    }

    // ------------------------------------------------------------------ the box

    /// The search box at `sr`, with its list.
    pub fn search_box(&mut self, ui: &mut egui::Ui, sr: Rect) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let id = Id::new("search_box");
        self.find.at = Some(sr);
        let focused = ctx.memory(|m| m.has_focus(id));
        let round = if self.find.open { CornerRadius { nw: 24, ne: 24, sw: 0, se: 0 } } else { CornerRadius::same(24) };
        if focused {
            ui.painter().add(egui::epaint::Shadow { offset: [0, 1], blur: 6, spread: 0, color: Color32::from_black_alpha(70) }.as_shape(sr, round));
        }
        ui.painter().rect_filled(sr, round, if focused { pal.search_focus } else { pal.search });
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sr.shrink2(vec2(6.0, 4.0))).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 4.0;
        if icon_btn(ui, icon::SEARCH, "Search", 18.0, pal.dim).clicked() {
            self.acts.push(Act::Search(self.search.clone()));
        }

        // the list: ↓ ↑ pick a row (taken before the box sees them), Enter takes it
        let t = ctx.input(|i| i.time);
        if focused || self.find.open {
            let h = &self.find.hits;
            if h.0 != self.search || h.1 != self.cur || t - h.2 > 2.0 || t < h.2 {
                self.find.hits = (self.search.clone(), self.cur, t, self.hits());
            }
        }
        let n = self.find.hits.3.len();
        let mut picked = None;
        if focused {
            ui.input_mut(|i| {
                if n > 0 && i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.find.pick = Some(self.find.pick.map_or(0, |p| (p + 1) % n));
                }
                if n > 0 && i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.find.pick = self.find.pick.map_or(Some(n - 1), |p| p.checked_sub(1));
                }
                if let Some(p) = self.find.pick.filter(|p| *p < n) {
                    if i.consume_key(Modifiers::NONE, Key::Enter) {
                        picked = Some(p);
                    }
                }
            });
        }
        let clear = !self.search.trim().is_empty();
        let tw = sr.right() - 104.0 - ui.next_widget_position().x;
        let hint = if self.folder.is_unified() { "Search mail in all accounts" } else { "Search mail" };
        let te = text_edit(ui, &mut self.search, font(16.0), false, "search", |t| t.id(id).frame(Frame::NONE).hint_text(hint).desired_width(tw).margin(Margin::symmetric(4, 6)));
        if self.focus_search {
            self.focus_search = false;
            te.request_focus();
            let end = self.search.chars().count();
            people::select(&ctx, id, (end, end));
        }
        if te.changed() {
            self.find.pick = None;
        }
        if te.gained_focus() {
            self.find.options = None;
            self.find.pick = None;
        }
        if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.acts.push(Act::Search(self.search.clone()));
        }
        // shown while the box has the focus, and while a click on the list is under way
        let over = self.find.list.is_some_and(|r| ui.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p)) && (i.pointer.any_down() || i.pointer.any_released())));
        self.find.open = te.has_focus() || over && self.find.open;
        if self.find.open {
            picked = self.search_list(&ctx, sr).or(picked);
        } else {
            self.find.list = None;
        }
        if let Some(h) = picked.and_then(|p| self.find.hits.3.get(p)).cloned() {
            match h.search() {
                Some(q) => {
                    self.search = q.into();
                    self.acts.push(Act::Search(q.into()));
                }
                None => {
                    if let Hit::Talk { id, .. } = &h {
                        self.name_folder();
                        self.acts.push(Act::Open(id.clone()));
                    }
                }
            }
            self.find.open = false;
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let button = |ui: &mut egui::Ui, x: f32, name: &str, i: &'static str, tip: &str| icon_at(ui, Rect::from_center_size(pos2(sr.right() - x, sr.center().y), vec2(40.0, 40.0)), Id::new(("search", name)), i, tip, 18.0, pal.dim, pal.hover);
        if clear && button(ui, 72.0, "clear", icon::CLOSE, "Clear search").clicked() {
            let own = text_of(&self.folder, self.labels_here());
            self.search.clear();
            if own.is_empty() {
                // (nothing was searched for yet)
                te.request_focus();
            } else {
                self.acts.push(Act::Go(if self.folder.is_unified() { Folder::Unified(String::new()) } else { crate::mail::HOME }));
            }
        }
        if button(ui, 28.0, "options", icon::TUNE, "Show search options").clicked() {
            match self.find.options.take() {
                Some(_) => {}
                None => self.open_options(&self.search.clone(), &ctx),
            }
        }
    }

    /// The list under the box. Returns the row that was clicked.
    fn search_list(&mut self, ctx: &egui::Context, sr: Rect) -> Option<usize> {
        let pal = self.pal;
        let hits = std::mem::take(&mut self.find.hits.3);
        let (mut picked, mut forget, mut chip) = (None, None, None);
        let typed = self.search.trim().to_string();
        let w = sr.width();
        let shown = egui::Area::new(Id::new("search_menu")).fixed_pos(sr.left_bottom()).order(Order::Foreground).show(ctx, |ui| {
            let round = CornerRadius { nw: 0, ne: 0, sw: 24, se: 24 };
            // (the shadow falls on what's below, not on the box)
            let below = ui.painter().with_clip_rect(Rect::everything_below(sr.bottom()));
            let ground = below.add(egui::Shape::Noop);
            let r = Frame::new().inner_margin(Margin { left: 0, right: 0, top: 0, bottom: 10 }).show(ui, |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 0.0;
                let line = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover()).0;
                ui.painter().rect_filled(line, 0.0, pal.line);
                ui.add_space(10.0);
                Frame::new().inner_margin(Margin::symmetric(16, 0)).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        for (name, t) in [("Has attachment", "has:attachment"), ("Last 7 days", "newer_than:7d"), ("From me", "from:me")] {
                            let on = tokens(&typed).iter().any(|x| x.eq_ignore_ascii_case(t));
                            if filter_chip(ui, name, on, false, &pal).clicked() {
                                chip = Some(edited(&typed, |x| x.eq_ignore_ascii_case(t), if on { "" } else { t }));
                            }
                        }
                    });
                });
                ui.add_space(8.0);
                for (k, h) in hits.iter().enumerate() {
                    let tall = matches!(h, Hit::Person(..) | Hit::Talk { .. });
                    let (r, resp) = ui.allocate_exact_size(vec2(w, if tall { 48.0 } else { 38.0 }), Sense::click());
                    if resp.hovered() && crate::widgets::mouse_moves(ui) {
                        self.find.pick = Some(k);
                    }
                    if self.find.pick == Some(k) {
                        ui.painter().rect_filled(r, 0.0, pal.hover);
                    }
                    let (x, tw) = (r.left() + 58.0, w - 58.0 - 20.0);
                    let sign = |i: &str| ui.painter().text(pos2(r.left() + 29.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(15.0), pal.dim);
                    let mid = |y: f32, g: std::sync::Arc<egui::Galley>| ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, pal.text);
                    let two = |a: &str, b: &str, tw: f32| {
                        mid(r.top() + 15.0, people::line(ui, a, &typed, 14.0, pal.text, pal.text, tw));
                        mid(r.top() + 33.0, people::line(ui, b, &typed, 12.0, pal.dim, pal.text, tw));
                    };
                    let mut x_hit = false;
                    match h {
                        Hit::Recent(q) => {
                            sign(icon::CLOCK);
                            mid(r.center().y, people::line(ui, q, &typed, 14.0, pal.text, pal.text, tw - 30.0));
                            // it can be taken off the list
                            if self.find.pick == Some(k) {
                                let c = pos2(r.right() - 26.0, r.center().y);
                                x_hit = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| Rect::from_center_size(c, vec2(28.0, 28.0)).contains(p)));
                                if x_hit {
                                    ui.painter().circle_filled(c, 13.0, pal.hover);
                                }
                                ui.painter().text(c, Align2::CENTER_CENTER, icon::CLOSE, icon_font(12.0), pal.dim);
                            }
                        }
                        Hit::Term(i, name, _) => {
                            sign(i);
                            mid(r.center().y, crate::bidi::truncated(ui.painter(), name, font(14.0), pal.text, tw));
                        }
                        Hit::Person(a, _) => {
                            let picture = people::picture(&self.accts, a);
                            avatar(ui, &mut self.images, Rect::from_center_size(pos2(r.left() + 29.0, r.center().y), vec2(32.0, 32.0)), &a.name, &a.email, &picture);
                            if a.name.is_empty() {
                                mid(r.center().y, people::line(ui, &a.email, &typed, 14.0, pal.text, pal.text, tw));
                            } else {
                                two(&a.name, &a.email, tw);
                            }
                        }
                        Hit::Talk { subject, who, date, file, .. } => {
                            sign(icon::MAIL);
                            let g = crate::bidi::text(ui.painter(), pos2(r.right() - 20.0, r.top() + 15.0), Align2::RIGHT_CENTER, list_date(*date), font(12.0), pal.dim);
                            if *file {
                                ui.painter().text(pos2(g.left() - 14.0, g.center().y), Align2::CENTER_CENTER, icon::ATTACH, icon_font(12.0), pal.dim);
                            }
                            two(subject, who, g.left() - 34.0 - x);
                        }
                        Hit::All(q) => {
                            sign(icon::SEARCH);
                            let g = crate::bidi::text(ui.painter(), pos2(r.right() - 20.0, r.center().y), Align2::RIGHT_CENTER, "Press ENTER", font(12.0), pal.dim);
                            mid(r.center().y, crate::bidi::truncated(ui.painter(), &format!("All search results for \"{q}\""), font(14.0), pal.text, g.left() - 16.0 - x));
                        }
                    }
                    let resp = if x_hit { resp.tip("Remove from recent searches") } else { resp };
                    if resp.clicked() {
                        match h {
                            Hit::Recent(q) if x_hit => forget = Some(q.clone()),
                            _ => picked = Some(k),
                        }
                    }
                }
            });
            let r = r.response.rect;
            let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(80) }.as_shape(r, round);
            below.set(ground, egui::Shape::Vec(vec![shadow.into(), egui::epaint::RectShape::filled(r, round, pal.search_focus).into()]));
        });
        self.find.list = Some(shown.response.rect);
        self.find.hits.3 = hits;
        if let Some(f) = forget {
            self.s.recent_searches.retain(|r| *r != f);
            if !self.demo {
                self.s.save();
            }
            self.find.hits.2 = f64::MAX;
            self.find.pick = None;
            ctx.memory_mut(|m| m.request_focus(Id::new("search_box")));
        }
        if let Some(q) = chip {
            self.search = q.clone();
            self.acts.push(Act::Search(q));
            self.find.open = false;
            ctx.memory_mut(|m| m.surrender_focus(Id::new("search_box")));
        }
        picked
    }

    // ------------------------------------------------------------------ the options

    /// The search options under the box.
    pub fn options_ui(&mut self, ctx: &egui::Context) {
        let (Some(mut o), Some(sr)) = (self.find.options.take(), self.find.at) else { return };
        let pal = self.pal;
        let screen = ctx.content_rect();
        let w = sr.width().max(560.0).min(screen.width() - 16.0);
        let me = self.me();
        let fresh = o.born + 2 > ctx.cumulative_frame_nr();
        let menu = Menu::is_any_open(ctx);
        let (mut go, mut filter) = (false, false);
        let labels: Vec<String> = self.labels_here().iter().filter(|l| !l.system).map(|l| l.name.clone()).collect();
        let shown = egui::Area::new(Id::new("search_options")).fixed_pos(pos2(sr.left().min(screen.right() - w - 8.0), sr.bottom() + 4.0)).order(Order::Foreground).show(ctx, |ui| {
            let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(90) };
            Frame::new().fill(pal.search_focus).corner_radius(16.0).shadow(shadow).inner_margin(Margin { left: 24, right: 24, top: 14, bottom: 18 }).show(ui, |ui| {
                ui.set_width(w - 48.0);
                go |= criteria_ui(ui, &pal, &self.accts, &mut self.images, &me, &mut o.c, "options", fresh);
                row(ui, &pal, "Date within", |ui| {
                    let names: Vec<&str> = WITHIN.iter().map(|w| w.0).collect();
                    choice(ui, &pal, 150.0, names[o.within], |ui| {
                        for (k, n) in names.iter().enumerate() {
                            if menu_item(ui, &pal, if k == o.within { icon::CHECK } else { "" }, n) {
                                o.within = k;
                            }
                        }
                    });
                    ui.add_space(16.0);
                    day_box(ui, &pal, &mut o.day, ui.available_width(), "options_day");
                });
                row(ui, &pal, "Search", |ui| {
                    let name = PLACES.iter().find(|p| p.1 == o.place).map(|p| p.0.to_string()).or_else(|| labels.iter().find(|l| label_term(l) == o.place).cloned()).unwrap_or_else(|| o.place.clone());
                    choice(ui, &pal, ui.available_width(), &name, |ui| {
                        let item = |ui: &mut egui::Ui, name: &str, t: &str, o: &mut Options| {
                            if menu_item(ui, &pal, if o.place == t { icon::CHECK } else { "" }, name) {
                                o.place = t.into();
                            }
                        };
                        for (name, t) in PLACES {
                            if name.is_empty() { menu_line(ui) } else { item(ui, name, t, &mut o) }
                        }
                        if !labels.is_empty() {
                            menu_line(ui);
                        }
                        for l in &labels {
                            item(ui, l, &label_term(l), &mut o);
                        }
                    });
                });
                ui.add_space(6.0);
                crate::widgets::check(ui, &mut o.c.attachment, "Has attachment");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        go |= crate::widgets::main_btn(ui, &pal, true, "Search");
                        ui.add_space(8.0);
                        let ok = !o.c.is_empty();
                        ui.add_enabled_ui(ok, |ui| filter = crate::widgets::link(ui, &pal, None, "Create filter").on_disabled_hover_text("A filter needs something to go by").clicked());
                    });
                });
            });
        });
        if filter {
            let f = crate::more::FilterForm { acct: me, c: o.c.clone(), step: 1, ..Default::default() };
            self.popup = Some(Popup::Filter(Box::new(f)));
            return;
        }
        if go {
            let q = o.query();
            self.search = q.clone();
            self.acts.push(Act::Search(q));
            return;
        }
        // a click anywhere else closes them (not one that closes one of their own menus)
        let out = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| !shown.response.rect.contains(p) && !sr.contains(p) && !ctx.layer_id_at(p).is_some_and(|l| l.order == Order::Tooltip));
        if !(out && !menu && !fresh || !menu && ctx.input(|i| i.key_pressed(Key::Escape))) {
            self.find.options = Some(o);
        }
    }

    // ------------------------------------------------------------------ the chips

    /// Gmail's chips over what was found; each puts something into the search or takes it out.
    pub fn search_chips(&mut self, ui: &mut egui::Ui, q: &str) {
        let pal = self.pal;
        let toks = tokens(q);
        let mut next: Option<String> = None;
        // (in a narrow window they go on in a second line)
        let inside = Frame::new().inner_margin(Margin { left: 16, right: 8, top: 6, bottom: 6 });
        inside.show(ui, |ui| ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            for (op, name) in [("from", "From"), ("to", "To")] {
                if op == "to" {
                    next = self.time_chip(ui, q, &toks).or(next.take());
                    next = file_chip(ui, &pal, q, &toks).or(next.take());
                }
                let now = toks.iter().find_map(|t| value(t, op)).map(String::from);
                let text = now.as_ref().map_or(name.to_string(), |v| format!("{name} {}", self.name_of(v)));
                let chip = filter_chip(ui, &text, now.is_some(), true, &pal);
                if chip.clicked() {
                    self.find.who.clear();
                }
                Menu::menu(&chip).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    if let Some(who) = self.who_menu(ui, now.is_some()) {
                        next = Some(edited(q, |t| value(t, op).is_some(), &if who.is_empty() { String::new() } else { term(op, &who) }));
                        ui.close();
                    }
                });
            }
            let on = toks.iter().any(|t| t.eq_ignore_ascii_case("is:unread"));
            if filter_chip(ui, "Is unread", on, false, &pal).clicked() {
                next = Some(edited(q, |t| t.eq_ignore_ascii_case("is:unread"), if on { "" } else { "is:unread" }));
            }
            ui.add_space(4.0);
            if crate::widgets::link(ui, &pal, None, "Advanced search").clicked() {
                self.open_options(q, &ui.ctx().clone());
            }
        }));
        if let Some(n) = next {
            self.search = n.clone();
            self.acts.push(Act::Search(n));
        }
    }

    fn name_of(&self, v: &str) -> String {
        if v.eq_ignore_ascii_case("me") {
            return "me".into();
        }
        let known = |a: &Account| a.contacts.iter().find(|c| c.is(v) && !c.name.is_empty()).map(|c| c.name.clone()).or_else(|| (a.info.email.eq_ignore_ascii_case(v) && !a.info.name.is_empty()).then(|| a.info.name.clone()));
        self.accts.iter().find_map(known).unwrap_or_else(|| v.to_string())
    }

    /// Whose mail: a box to type in, and people. Returns the address ("": anyone's).
    fn who_menu(&mut self, ui: &mut egui::Ui, on: bool) -> Option<String> {
        let pal = self.pal;
        const W: f32 = 320.0;
        ui.set_width(W);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut out = None;
        let r = text_edit(ui, &mut self.find.who, font(14.0), false, "chip_who", |t| t.desired_width(W).hint_text("Name or email address").margin(Margin::symmetric(8, 7)));
        if !r.has_focus() && !r.lost_focus() {
            r.request_focus();
        }
        let typed = self.find.who.trim().to_string();
        let found = if typed.is_empty() {
            // who's in what was found, most of it first
            let mut n: Vec<(usize, Address)> = vec![];
            for m in self.list().into_iter().flat_map(|l| l.threads.iter()).flat_map(|t| t.messages.iter()) {
                match n.iter_mut().find(|x| x.1.is(&m.from_email)) {
                    Some(x) => x.0 += 1,
                    None => n.push((1, Address { name: m.from_name.clone(), email: m.from_email.clone() })),
                }
            }
            n.sort_by_key(|x| std::cmp::Reverse(x.0));
            n.into_iter().map(|x| x.1).filter(|a| !a.email.is_empty()).take(6).collect()
        } else {
            people::suggest(&self.accts, &self.me(), &typed, &[])
        };
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !typed.is_empty() {
            out = Some(typed.clone());
        }
        ui.add_space(6.0);
        if on && typed.is_empty() && menu_item(ui, &pal, icon::CLOSE, "Anyone") {
            out = Some(String::new());
        }
        for a in &found {
            let (r, resp) = ui.allocate_exact_size(vec2(W, 46.0), Sense::click());
            if lit(&resp) {
                ui.painter().rect_filled(r, 4.0, pal.hover);
            }
            let picture = people::picture(&self.accts, a);
            avatar(ui, &mut self.images, Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(30.0, 30.0)), &a.name, &a.email, &picture);
            let (x, w) = (r.left() + 48.0, W - 56.0);
            let name = if a.name.is_empty() { &a.email } else { &a.name };
            let g = people::line(ui, name, &typed, 14.0, pal.text, pal.text, w);
            ui.painter().galley(pos2(x, if a.name.is_empty() { r.center().y - g.size().y / 2.0 } else { r.top() + 4.0 }), g, pal.text);
            if !a.name.is_empty() {
                ui.painter().galley(pos2(x, r.top() + 24.0), people::line(ui, &a.email, &typed, 12.0, pal.dim, pal.text, w), pal.dim);
            }
            if resp.clicked() {
                out = Some(a.email.clone());
            }
        }
        out
    }

    fn time_chip(&mut self, ui: &mut egui::Ui, q: &str, toks: &[String]) -> Option<String> {
        let pal = self.pal;
        let set: Vec<&String> = toks.iter().filter(|t| is_time(t)).collect();
        let day = |op: &str| set.iter().find_map(|t| value(t, op)).and_then(read_day);
        // (the last day is the one before "before")
        let (a, b) = (day("after"), day("before").and_then(|d| d.pred_opt()));
        let text = match &set[..] {
            [] => "Any time".to_string(),
            [one] if TIMES.iter().any(|t| t.1 == one.as_str()) => TIMES.iter().find(|t| t.1 == one.as_str()).unwrap().0.into(),
            _ => match (a, b) {
                (Some(a), Some(b)) if a == b => day_text(a),
                (Some(a), Some(b)) => format!("{} – {}", day_text(a), day_text(b)),
                (Some(a), None) => format!("Since {}", day_text(a)),
                (None, Some(b)) => format!("Until {}", day_text(b)),
                _ => "Custom range".into(),
            },
        };
        let chip = filter_chip(ui, &text, !set.is_empty(), true, &pal);
        if chip.clicked() {
            self.find.custom = None;
        }
        let mut out = None;
        Menu::menu(&chip).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let Some(c) = &mut self.find.custom else {
                menu_rows(ui, 210.0);
                let sign = |on: bool| if on { icon::CHECK } else { "" };
                let mut pick = |ui: &mut egui::Ui, name: &str, t: &str| {
                    if menu_item(ui, &pal, sign(if t.is_empty() { set.is_empty() } else { set.iter().any(|x| *x == t) }), name) {
                        out = Some(edited(q, is_time, t));
                        ui.close();
                    }
                };
                pick(ui, "Any time", "");
                for (k, (name, t)) in TIMES.iter().enumerate() {
                    if k == 3 {
                        menu_line(ui);
                    }
                    pick(ui, name, t);
                }
                menu_line(ui);
                if menu_row(ui, &pal, "", "Custom range…").clicked() {
                    self.find.custom = Some((a.map(day_text).unwrap_or_default(), b.map(day_text).unwrap_or_default(), false));
                }
                return;
            };
            // from ... to ..., with a calendar for the one that's being filled in
            ui.set_width(238.0);
            for (k, (name, text)) in [("From", &mut c.0), ("To", &mut c.1)].into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (r, _) = ui.allocate_exact_size(vec2(48.0, 32.0), Sense::hover());
                    crate::bidi::text(ui.painter(), pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, name, font(14.0), pal.dim);
                    let bad = !text.trim().is_empty() && read_day(text).is_none();
                    let w = ui.available_width() - 4.0;
                    let r = text_edit(ui, text, font(14.0), false, &format!("range_{k}"), |t| t.frame(Frame::NONE).desired_width(w).hint_text("Any day").margin(Margin::symmetric(0, 6)));
                    if r.gained_focus() {
                        c.2 = k == 1;
                    }
                    underline(ui, &pal, r.rect, c.2 == (k == 1), bad && !r.has_focus());
                });
            }
            ui.add_space(6.0);
            let now = if c.2 { &mut c.1 } else { &mut c.0 };
            let mut day = read_day(now).unwrap_or_else(|| chrono::Local::now().date_naive());
            let id = Id::new("range_month");
            let mut month = ui.data(|d| d.get_temp::<NaiveDate>(id)).unwrap_or(day);
            if crate::more::calendar(ui, &pal, &mut month, &mut day, None) {
                *now = day_text(day);
                // (then the other end)
                c.2 = !c.2 && c.1.is_empty();
            }
            ui.data_mut(|d| d.insert_temp(id, month));
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (a, b) = (read_day(&c.0), read_day(&c.1));
                let bad = |s: &str| !s.trim().is_empty() && read_day(s).is_none();
                let ok = (a.is_some() || b.is_some()) && !bad(&c.0) && !bad(&c.1);
                if crate::widgets::main_btn(ui, &pal, ok, "Apply") {
                    // (the wrong way round still says which days)
                    let (a, b) = if let (Some(x), Some(y)) = (a, b) { (Some(x.min(y)), Some(x.max(y))) } else { (a, b) };
                    let mut t: Vec<String> = a.map(|a| format!("after:{}", a.format("%Y/%-m/%-d"))).into_iter().collect();
                    t.extend(b.and_then(|b| b.succ_opt()).map(|b| format!("before:{}", b.format("%Y/%-m/%-d"))));
                    out = Some(edited(q, is_time, &t.join(" ")));
                    ui.close();
                }
            });
        });
        out
    }
}

fn file_chip(ui: &mut egui::Ui, pal: &Pal, q: &str, toks: &[String]) -> Option<String> {
    let now = toks.iter().find(|t| is_file(t));
    let name = now.and_then(|t| KINDS.iter().find(|k| k.2.eq_ignore_ascii_case(t))).map_or("Has attachment", |k| if k.2 == "has:attachment" { "Has attachment" } else { k.0 });
    let chip = filter_chip(ui, name, now.is_some(), true, pal);
    let mut out = None;
    Menu::menu(&chip).show(|ui| {
        menu_rows(ui, 210.0);
        for (k, (name, i, t)) in KINDS.iter().enumerate() {
            if menu_item(ui, pal, i, name) {
                out = Some(edited(q, is_file, t));
            }
            if k == 0 {
                menu_line(ui);
            }
        }
        if now.is_some() {
            menu_line(ui);
            if menu_item(ui, pal, icon::CLOSE, "With or without") {
                out = Some(edited(q, is_file, ""));
            }
        }
    });
    out
}

// ---------------------------------------------------------------------- the form's rows

const LEFT: f32 = 150.0;

fn row(ui: &mut egui::Ui, pal: &Pal, name: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_height(36.0);
        let (r, _) = ui.allocate_exact_size(vec2(LEFT, 36.0), Sense::hover());
        crate::bidi::text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, name, font(14.0), pal.dim);
        add(ui);
    });
}

fn underline(ui: &egui::Ui, pal: &Pal, r: Rect, on: bool, bad: bool) {
    let (h, color) = if bad { (2.0, pal.red) } else if on { (2.0, pal.accent) } else { (1.0, pal.line) };
    ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - h), r.max), 0.0, color);
}

/// A box to type in, with a line under it as Gmail's forms have them.
fn entry(ui: &mut egui::Ui, pal: &Pal, text: &mut String, w: f32, salt: &str) -> Response {
    let r = text_edit(ui, text, font(14.0), false, salt, |t| t.frame(Frame::NONE).desired_width(w).margin(Margin::symmetric(0, 6)));
    let line = Rect::from_min_size(r.rect.min, vec2(w, r.rect.height()));
    underline(ui, pal, line, r.has_focus(), false);
    r
}

/// A choice from a menu, looking like the boxes around it.
fn choice(ui: &mut egui::Ui, pal: &Pal, w: f32, now: &str, list: impl FnOnce(&mut egui::Ui)) {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let g = crate::bidi::truncated(ui.painter(), now, font(14.0), pal.text, w - 28.0);
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, pal.text);
    triangle(ui.painter(), pos2(r.right() - 10.0, r.center().y), pal.dim);
    underline(ui, pal, r, resp.hovered() || resp.has_focus(), false);
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    Menu::menu(&resp).show(|ui| {
        menu_rows(ui, w.min(220.0));
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| list(ui));
    });
}

/// A day: typed, or picked from a calendar.
fn day_box(ui: &mut egui::Ui, pal: &Pal, text: &mut String, w: f32, salt: &str) {
    let bad = !text.trim().is_empty() && read_day(text).is_none();
    let r = text_edit(ui, text, font(14.0), false, salt, |t| t.frame(Frame::NONE).desired_width(w - 38.0).hint_text("Any time").margin(Margin::symmetric(0, 6)));
    let line = Rect::from_min_size(r.rect.min, vec2(w, r.rect.height()));
    underline(ui, pal, line, r.has_focus(), bad && !r.has_focus());
    let b = icon_at(ui, Rect::from_center_size(pos2(line.right() - 16.0, line.center().y), vec2(28.0, 28.0)), Id::new(("day_box", salt)), icon::EVENT, "Pick a day", 15.0, pal.dim, pal.hover);
    let id = Id::new(("day_month", salt));
    let mut day = read_day(text).unwrap_or_else(|| chrono::Local::now().date_naive());
    let mut month = if b.clicked() { day } else { ui.data(|d| d.get_temp::<NaiveDate>(id)).unwrap_or(day) };
    Menu::from_toggle_button_response(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if crate::more::calendar(ui, pal, &mut month, &mut day, None) {
            *text = day_text(day);
            ui.close();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, month));
}

/// A box for people, with those it could be under it. Returns whether Enter was pressed in it.
fn person_entry(ui: &mut egui::Ui, pal: &Pal, accts: &[Account], images: &mut Images, me: &str, text: &mut String, salt: &str, focus: bool) -> bool {
    /// (the row the arrows are at, and whether Esc closed the list)
    type State = (Option<usize>, bool);
    let key = Id::new(("person_entry", salt));
    let mut s: State = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let had = ui.data(|d| d.get_temp::<Id>(key.with("box"))).is_some_and(|b| ui.memory(|m| m.has_focus(b)));
    // (there can be several: "a@x.com OR b@x.com")
    let at = text.rfind(',').map(|i| i + 1).max(text.rfind(" OR ").map(|i| i + 4)).unwrap_or(0);
    let typed = text[at..].trim().to_string();
    let whole = crate::mime::parse_addresses(&typed).first().is_some_and(|a| a.valid() && a.email.eq_ignore_ascii_case(&typed));
    let found = if typed.is_empty() || whole || s.1 { vec![] } else { people::suggest(accts, me, &typed, &[]) };
    let mut take = None;
    if had && !found.is_empty() {
        let n = found.len();
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                s.0 = Some(s.0.map_or(0, |p| (p + 1) % n));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                s.0 = s.0.map_or(Some(n - 1), |p| p.checked_sub(1));
            }
            if s.0.is_some() && (i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab)) {
                take = s.0;
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                s.1 = true;
            }
        });
    }
    let w = ui.available_width();
    let r = entry(ui, pal, text, w, salt);
    ui.data_mut(|d| d.insert_temp(key.with("box"), r.id));
    if focus {
        r.request_focus();
    }
    if r.changed() {
        s = (None, false);
    }
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if (r.has_focus() || had) && !found.is_empty() && !s.1 {
        let (over, click) = people::pick_list(ui, pal, images, accts, key.with("list"), &found, &typed, r.rect.left_bottom() + vec2(0.0, 2.0), s.0);
        s.0 = over.or(s.0);
        take = click.or(take);
        if r.has_focus() {
            people::hold_keys(ui.ctx(), r.id);
        }
    }
    if let Some(k) = take {
        text.truncate(at);
        if at > 0 && !text.ends_with(' ') {
            text.push(' ');
        }
        *text += &found[k].email;
        let end = text.chars().count();
        r.request_focus();
        people::select(ui.ctx(), r.id, (end, end));
        s = (None, false);
    }
    ui.data_mut(|d| d.insert_temp(key, s));
    enter
}

/// The rows the search options and the filter form share, down to the size. `focus`: the cursor
/// goes into the first one. Returns whether Enter was pressed.
#[allow(clippy::too_many_arguments)]
pub fn criteria_ui(ui: &mut egui::Ui, pal: &Pal, accts: &[Account], images: &mut Images, me: &str, c: &mut Criteria, salt: &str, focus: bool) -> bool {
    let mut enter = false;
    let line = |ui: &mut egui::Ui, text: &mut String, w: f32, salt: String| {
        let r = entry(ui, pal, text, w, &salt);
        r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    };
    row(ui, pal, "From", |ui| enter |= person_entry(ui, pal, accts, images, me, &mut c.from, &format!("{salt}_from"), focus));
    row(ui, pal, "To", |ui| enter |= person_entry(ui, pal, accts, images, me, &mut c.to, &format!("{salt}_to"), false));
    row(ui, pal, "Subject", |ui| enter |= line(ui, &mut c.subject, ui.available_width(), format!("{salt}_subject")));
    row(ui, pal, "Includes the words", |ui| enter |= line(ui, &mut c.words, ui.available_width(), format!("{salt}_words")));
    row(ui, pal, "Doesn't have", |ui| enter |= line(ui, &mut c.without, ui.available_width(), format!("{salt}_without")));
    row(ui, pal, "Size", |ui| {
        let than = ["greater than", "less than"];
        choice(ui, pal, 150.0, than[c.smaller as usize], |ui| {
            for (k, n) in than.iter().enumerate() {
                if menu_item(ui, pal, if (k == 1) == c.smaller { icon::CHECK } else { "" }, n) {
                    c.smaller = k == 1;
                }
            }
        });
        ui.add_space(16.0);
        let w = ui.available_width() - 16.0 - 90.0;
        enter |= line(ui, &mut c.size, w, format!("{salt}_size"));
        ui.add_space(16.0);
        choice(ui, pal, 90.0, UNITS[c.unit].0, |ui| {
            for (k, u) in UNITS.iter().enumerate() {
                if menu_item(ui, pal, if k == c.unit { icon::CHECK } else { "" }, u.0) {
                    c.unit = k;
                }
            }
        });
    });
    enter
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_a_search() {
        assert_eq!(tokens("  from:(ron cohen) \"big news\"  -{a b} x"), ["from:(ron cohen)", "\"big news\"", "-{a b}", "x"]);
        // (a bracket that isn't closed yet, while it's being typed)
        assert_eq!(tokens("hi subject:(one tw"), ["hi", "subject:(one tw"]);
        assert_eq!(tokens(" ) a"), [")", "a"]);
        assert_eq!(edited("ron newer_than:7d is:unread", is_time, "older_than:1y"), "ron is:unread older_than:1y");
        assert_eq!(edited("from:(ron cohen) hi", |t| value(t, "from").is_some(), ""), "hi");
    }

    #[test]
    fn a_form_and_its_search() {
        let o = Options::read("from:ron@x.com to:(a b) subject:\"big news\" budget 2026 -{draft old} has:attachment larger:5M in:sent");
        assert_eq!((o.c.from.as_str(), o.c.to.as_str(), o.c.subject.as_str(), o.c.words.as_str(), o.c.without.as_str()), ("ron@x.com", "a b", "\"big news\"", "budget 2026", "draft old"));
        assert_eq!((o.c.attachment, o.c.smaller, o.c.size.as_str(), UNITS[o.c.unit].0, o.place.as_str()), (true, false, "5", "MB", "in:sent"));
        assert_eq!(o.query(), "from:ron@x.com to:(a b) subject:(\"big news\") budget 2026 -{draft old} has:attachment larger:5M in:sent");
        // what the form has no place for stays as it is
        for q in ["from:a OR from:b", "is:unread cc:dan@x.com", "from:a from:b", "-old rfc822msgid:x@y", "category:primary hi"] {
            let back = Options::read(q).query();
            let sorted = |s: &str| {
                let mut v = tokens(s);
                v.sort();
                v
            };
            assert_eq!(sorted(&back), sorted(q), "{q}");
        }
        assert_eq!(Options::read("from:a OR from:b").c.words, "from:a OR from:b");
        let half = Criteria { size: "1.5".into(), smaller: true, ..Default::default() };
        assert_eq!(half.query(), "smaller:1536K");
        assert!(Criteria { size: "abc".into(), ..Default::default() }.is_empty());
        assert_eq!(Options::read("larger:500").query(), "larger:500");
    }

    #[test]
    fn days_around_a_day() {
        let o = Options { within: 0, day: "2026/3/5".into(), ..Default::default() };
        assert_eq!(o.query(), "after:2026/3/4 before:2026/3/7");
        let back = Options::read(&format!("hi {}", o.query()));
        assert_eq!((back.within, back.day.as_str(), back.c.words.as_str()), (0, "Mar 5, 2026", "hi"));
        let o = Options { within: 4, day: "Jan 15, 2026".into(), ..Default::default() };
        assert_eq!(o.query(), "after:2025/12/15 before:2026/2/16");
        assert_eq!(Options::read(&o.query()).query(), o.query());
        // one that isn't "within" anything stays with the words
        assert_eq!(Options::read("after:2026/1/1 before:2026/1/20").c.words, "after:2026/1/1 before:2026/1/20");
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);
        assert_eq!((read_day("3/5/2026"), read_day("5.3.2026"), read_day("March 5, 2026"), read_day("5 Mar 2026")), (d(2026, 3, 5), d(2026, 3, 5), d(2026, 3, 5), d(2026, 3, 5)));
        assert_eq!((read_day("3/5/26"), read_day("soon"), read_day("13/13/2026")), (d(2026, 3, 5), None, None));
    }

    #[test]
    fn days_for_the_api() {
        let at = |y, m, d| chrono::Local.with_ymd_and_hms(y, m, d, 0, 0, 0).earliest().unwrap().timestamp();
        assert_eq!(for_gmail("ron after:2026/1/2 before:2026-02-03 \"after:x\""), format!("ron after:{} before:{} \"after:x\"", at(2026, 1, 2), at(2026, 2, 3)));
        assert_eq!(for_gmail("{older:1/2/2026 is:unread}  after:1700000000 newer_than:7d"), format!("{{older:{} is:unread}}  after:1700000000 newer_than:7d", at(2026, 1, 2)));
        assert_eq!(for_gmail(""), "");
    }

    #[test]
    fn folders_and_their_searches() {
        let l = |id: &str, name: &str| Label { id: id.into(), name: name.into(), ..Default::default() };
        let labels = [l("Label_1", "Work/Big clients"), l("Label_2", "a b"), l("Label_3", "a-b"), l("Label_4", "משפחה")];
        assert_eq!(text_of(&Folder::Label("Label_1".into()), &labels), "label:work-big-clients");
        assert_eq!(folder_of(" label:work-big-clients ", &labels), Some(Folder::Label("Label_1".into())));
        assert_eq!(folder_of("label:a-b", &labels), None, "that could be either");
        assert_eq!(folder_of("label:משפחה", &labels), Some(Folder::Label("Label_4".into())));
        assert_eq!(folder_of("IN:sent", &labels), Some(Folder::Label(SENT.into())));
        assert_eq!(folder_of("in:sent hi", &labels), None);
        assert_eq!(text_of(&Folder::Label(CAT_SOCIAL.into()), &[]), "category:social");
    }
}
