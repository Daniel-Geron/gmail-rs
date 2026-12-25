//! A message being written: who it goes to, its text and files, and how it becomes mail. The
//! windows it's written in are in write.rs, its way out in outbox.rs.

use crate::api::Api;
use crate::config::AccountInfo;
use crate::mime::{Outgoing, Part, cids, parse_addresses};
use crate::model::{Address, Message};
use crate::outbox::{Out, Slot};
use crate::rich::Rich;
use egui::Id;
use serde::{Deserialize, Deserializer, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Kind {
    New,
    Reply,
    ReplyAll,
    Forward,
}

/// The people in To, Cc or Bcc, and what's being typed after them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct People {
    pub list: Vec<Address>,
    pub typing: String,
}

impl<'de> Deserialize<'de> for People {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            /// (one long text, before 0.4)
            Old(String),
            New {
                list: Vec<Address>,
                #[serde(default)]
                typing: String,
            },
        }
        Ok(match Saved::deserialize(d)? {
            Saved::Old(s) => People::from(parse_addresses(&s)),
            Saved::New { list, typing } => People { list, typing },
        })
    }
}

impl From<Vec<Address>> for People {
    fn from(all: Vec<Address>) -> People {
        let mut p = People::default();
        all.into_iter().for_each(|a| p.add(a));
        p
    }
}

impl People {
    /// Adds someone, once.
    pub fn add(&mut self, a: Address) {
        match self.list.iter_mut().find(|x| !a.email.is_empty() && x.is(&a.email)) {
            Some(x) if x.name.is_empty() => x.name = a.name,
            Some(_) => {}
            None => self.list.push(a),
        }
    }

    /// What's been typed becomes addresses too.
    pub fn commit(&mut self) {
        let typed = std::mem::take(&mut self.typing);
        crate::mime::typed_addresses(&typed).into_iter().for_each(|a| self.add(a));
    }

    pub fn all(&self) -> Vec<Address> {
        let mut p = self.clone();
        p.commit();
        p.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.typing.trim().is_empty()
    }
}

/// The mail that's answered, once it's part of the text (see `Compose::unfold`). For as long as
/// nobody changes it there, it goes out the way it came, with all its looks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unfolded {
    /// (of that part of the text)
    print: u64,
    html: Option<String>,
    text: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Compose {
    pub id: u64,
    pub kind: Kind,
    pub from: Address,
    pub to: People,
    pub cc: People,
    pub bcc: People,
    pub show_cc: bool,
    #[serde(default)]
    pub show_bcc: bool,
    pub subject: String,
    pub body: String,
    /// bold, links, lists… of the body
    pub rich: Rich,
    /// the signature put under the text
    pub sig: String,
    #[serde(deserialize_with = "read_files")]
    pub files: Vec<Part>,
    pub thread: Option<String>,
    /// the message it answers or forwards
    #[serde(default)]
    pub answers: String,
    pub in_reply_to: String,
    pub references: String,
    /// the mail that's answered or forwarded, while it isn't in the text
    pub quote_html: Option<String>,
    pub quote_text: Option<String>,
    #[serde(default)]
    pub unfolded: Option<Unfolded>,
    /// the text's own HTML as it was read from a draft, good for as long as nothing is changed:
    /// a table made in Gmail survives being opened and sent here. (what [`Self::own_print`] says, HTML)
    #[serde(default)]
    pub source: Option<(u64, String)>,
    /// "Plain text mode": it goes without any formatting
    #[serde(default)]
    pub plain: bool,
    pub minimized: bool,
    pub maximized: bool,
    /// shown inside the open conversation instead of as a window
    pub inline: bool,
    /// the draft in Gmail it's saved as
    #[serde(default, alias = "draft_id")]
    pub draft: Slot,
    /// "Send" was clicked: how far it is (see outbox.rs)
    #[serde(default)]
    pub out: Option<Out>,
    pub dirty_since: Option<f64>,
    #[serde(skip)]
    pub saving: bool,
    pub saved_note: String,
    pub focus: u8,
    pub show_quote: bool,
    /// closed by the user; goes away once its draft is saved
    pub closing: bool,
    /// names this message's copy on disk (see keep.rs)
    pub key: String,
    /// the copy on disk has the current text
    #[serde(skip)]
    pub kept: bool,
    #[serde(skip)]
    pub ui: Ui,
    /// "Send & archive": the conversation leaves the inbox once this is sent
    #[serde(default)]
    pub archive_after: bool,
    /// an emoji reaction (Gmail's format) rather than a message
    #[serde(default)]
    pub reaction: Option<String>,
    /// the answer to an invitation rather than a message: its calendar file
    #[serde(default)]
    pub calendar: Option<String>,
}

/// How its window looks right now: nothing worth keeping.
#[derive(Clone, Default)]
pub struct Ui {
    /// the boxes of To (1), Cc (2) and Bcc (3), of the subject and of the text, and "Send"
    pub boxes: [Option<Id>; 4],
    pub subject_id: Option<Id>,
    pub body_id: Option<Id>,
    pub send_id: Option<Id>,
    /// which of To, Cc and Bcc gets the cursor next
    pub focus: Option<u8>,
    /// the highlighted person in the suggestions, and whether the arrows or the mouse put it there
    pub pick: usize,
    pub picked: bool,
    /// Esc closed the suggestions
    pub no_list: bool,
    /// who was found for (what's typed, how many people are there already)
    pub hits: Option<((String, usize), Vec<Address>)>,
    /// the chip that's selected: (box, index)
    pub chip: Option<(u8, usize)>,
    /// To, Cc and Bcc are open (else one line with the names)
    pub people_open: bool,
    /// what's selected in the text (or where the cursor is), start first
    pub sel: (usize, usize),
    /// ... and where that is on screen: just under it, at its left
    pub sel_at: Option<egui::Pos2>,
    /// a menu or a dialog is working on the text: what's selected stays marked
    pub hold: bool,
    /// one of the toolbars' menus is open, and where the toolbars are
    pub menu: bool,
    /// what a key asked for: the menu of "From", or the spellings of the next wrong word
    pub pick_from: bool,
    pub spell: bool,
    /// ... and where that one is (the menu is at the mouse otherwise)
    pub spell_at: Option<egui::Pos2>,
    /// some menu was open when this frame began (Esc is for that, then)
    pub had_menu: bool,
    pub tools: Option<egui::Rect>,
    /// the picture that's selected (its place in the text)
    pub picture: Option<usize>,
    pub history: crate::history::History,
    /// how high the quote and the files under the text are
    pub under: f32,
    /// scroll down to the file that was just added
    pub show_files: bool,
    /// how many files are still being read, and whether it's sent when they're there
    pub loading: usize,
    pub send_after: bool,
    /// frames left in which to scroll the reply into view
    pub reveal: u8,
    /// the user works in this one (what was clicked last belongs to it), and in which box of it:
    /// 1 To, 4 Cc, 5 Bcc, 2 the subject, 3 the text
    pub mine: bool,
    pub last: u8,
    /// (app time:) the last draft Gmail got, the first change after that, the next try if saving
    /// failed, and when it was last worked on
    pub saved_at: f64,
    pub unsaved_since: Option<f64>,
    pub retry_at: f64,
    pub used: f64,
    /// ... and the last copy on disk
    pub kept_at: f64,
    /// the user knows that its draft couldn't be saved
    pub told: bool,
    /// the quoted mail as a message of its own, for showing it (and what it was made from)
    pub quote: Option<(u64, Arc<Message>)>,
}

/// Attachments in a copy on disk: from 0.4 on their bytes are in files of their own; before,
/// they were in here as base64.
fn read_files<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Part>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        New(Part),
        Old(String, String, String),
    }
    use base64::Engine;
    let all: Vec<Saved> = Deserialize::deserialize(d)?;
    Ok(all
        .into_iter()
        .map(|f| match f {
            Saved::New(p) => p,
            Saved::Old(name, mime, data) => Part::new(&name, &mime, base64::engine::general_purpose::STANDARD.decode(data).unwrap_or_default()),
        })
        .collect())
}

/// Gmail's limit for one message's attachments.
pub const MAX_FILES: usize = 25 * 1024 * 1024;

/// The word that says there's a file with a message, if its text has one.
pub fn mentions_attachment(body: &str) -> Option<String> {
    const EN: [&str; 6] = ["attached", "attachment", "attachments", "attaching", "enclosed", "attach"];
    const HE: [&str; 10] = ["מצורף", "מצורפת", "מצורפים", "מצורפות", "צירפתי", "מצרף", "מצרפת", "מצרפים", "מצ\"ב", "מצ״ב"];
    let low = body.to_lowercase();
    let mut words = low.split(|c: char| !c.is_alphanumeric() && c != '"' && c != '״');
    words.find(|w| EN.contains(w) || HE.contains(w) || w.strip_prefix(['ה', 'ב', 'ו', 'ש']).is_some_and(|w| HE.contains(&w))).map(String::from)
}

fn re(subject: &str, prefix: &str) -> String {
    let s = subject.trim();
    let low = s.to_lowercase();
    if low.starts_with(&format!("{}:", prefix.to_lowercase())) || (prefix == "Fwd" && low.starts_with("fw:")) {
        s.to_string()
    } else {
        format!("{prefix}: {s}")
    }
}

/// The same mailbox: Gmail ignores dots and what's after a plus.
pub fn same_mailbox(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = s.trim().to_lowercase();
        match s.split_once('@') {
            Some((user, host)) if host == "gmail.com" || host == "googlemail.com" => format!("{}@gmail.com", user.split('+').next().unwrap_or(user).replace('.', "")),
            _ => s,
        }
    };
    norm(a) == norm(b)
}

/// "Thu, Dec 24, 2026 at 2:14 PM"
fn when(ms: i64) -> String {
    crate::model::local(ms).format("%a, %b %-d, %Y at %-I:%M %p").to_string()
}

/// Name <a@b.com>, the address a link.
fn person_html(a: &Address) -> String {
    let e = crate::html::escape(&a.email);
    let link = format!("&lt;<a href=\"mailto:{e}\">{e}</a>&gt;");
    if a.name.is_empty() { link } else { format!("{} {link}", crate::html::escape(&a.name)) }
}

fn person_text(a: &Address) -> String {
    if a.name.is_empty() { format!("<{}>", a.email) } else { a.full() }
}

pub fn html_to_text(html: &str) -> String {
    crate::render::plain_text_of(&crate::render::Compiler::new(&[], None).compile(&crate::html::parse(html).root))
}

/// The message's text for quoting it: as HTML, and as plain text.
fn body_of(m: &Message) -> (String, String) {
    let html = match (&m.html, &m.text) {
        (Some(h), _) => crate::html::quote(h),
        (None, Some(t)) => crate::mime::text_to_html(t.replace("\r\n", "\n").trim_end()),
        _ => String::new(),
    };
    let text = match (&m.text, &m.html) {
        (Some(t), _) if !t.trim().is_empty() => t.clone(),
        (_, Some(h)) => html_to_text(h),
        _ => String::new(),
    };
    (html, text.replace("\r\n", "\n").trim_end().to_string())
}

/// What's above the mail that's answered, if that's in the text (else all of it).
fn above<'a>(body: &'a str, rich: &Rich) -> &'a str {
    let Some(n) = rich.old_from(body) else { return body };
    let at = body.char_indices().nth(n).map_or(body.len(), |x| x.0);
    // (without its last line's end, and an empty line between the two)
    let top = body[..at].strip_suffix('\n').unwrap_or("");
    top.strip_suffix('\n').unwrap_or(top)
}

impl Compose {
    pub fn new(id: u64, info: &AccountInfo, sig: &str) -> Compose {
        Compose {
            id,
            kind: Kind::New,
            from: info.sender(),
            to: People::default(),
            cc: People::default(),
            bcc: People::default(),
            show_cc: false,
            show_bcc: false,
            subject: String::new(),
            body: if sig.is_empty() { String::new() } else { format!("\n\n-- \n{sig}") },
            rich: Rich::default(),
            sig: sig.to_string(),
            files: vec![],
            thread: None,
            answers: String::new(),
            in_reply_to: String::new(),
            references: String::new(),
            quote_html: None,
            quote_text: None,
            unfolded: None,
            source: None,
            plain: false,
            minimized: false,
            maximized: false,
            inline: false,
            draft: Slot::default(),
            out: None,
            dirty_since: None,
            saving: false,
            saved_note: String::new(),
            focus: 1,
            show_quote: false,
            closing: false,
            key: format!("{:016x}", crate::mime::random()),
            kept: false,
            ui: Ui::default(),
            archive_after: false,
            reaction: None,
            calendar: None,
        }
    }

    /// It was sent with one click rather than written: what it is.
    pub fn quick(&self) -> Option<&'static str> {
        match (&self.reaction, &self.calendar) {
            (Some(_), _) => Some("reaction"),
            (_, Some(_)) => Some("answer"),
            _ => None,
        }
    }

    /// Something changed at `t`: save the draft (and the copy on disk) soon.
    pub fn touch(&mut self, t: f64) {
        self.dirty_since = Some(t);
        self.kept = false;
    }

    /// The text above the mail that's answered, without the signature.
    pub fn own_text(&self) -> &str {
        let top = above(&self.body, &self.rich);
        if self.sig.is_empty() { top } else { top.strip_suffix(&format!("-- \n{}", self.sig)).unwrap_or(top) }
    }

    /// Whether the signature is there.
    pub fn signed(&self) -> bool {
        self.own_text().len() < above(&self.body, &self.rich).len()
    }

    /// The parts of the text that were written here: above the mail that's answered, and between
    /// its lines (in characters). The signature isn't one.
    pub fn own_parts(&self) -> Vec<(usize, usize)> {
        let mut out = vec![(0, self.own_text().chars().count())];
        if let Some(from) = self.rich.old_from(&self.body) {
            out.extend(self.rich.own_lines(&self.body, from));
        }
        out
    }

    /// What was written here.
    pub fn written(&self) -> String {
        let c: Vec<char> = self.body.chars().collect();
        self.own_parts().iter().map(|&(a, b)| c[a..b].iter().collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    /// Puts this signature under the text, in place of the one that's there (empty: none).
    pub fn set_signature(&mut self, sig: &str) {
        let own = self.own_text();
        let new = match self.signed() {
            _ if sig.is_empty() => own.trim_end().to_string(),
            true => format!("{own}-- \n{sig}"),
            false => format!("{}\n\n-- \n{sig}", own.trim_end_matches('\n')),
        };
        let rest = &self.body[above(&self.body, &self.rich).len()..];
        let gap = if rest.is_empty() || rest.starts_with('\n') { "" } else { "\n\n" };
        let new = format!("{new}{gap}{rest}");
        let old = std::mem::replace(&mut self.body, new);
        self.rich.edited(&old, &mut self.body, None);
        self.sig = sig.to_string();
    }

    // ---------------------------------------------------------- the mail that's answered

    /// Whether it can be part of the text. One that's made of tables and pictures from the web
    /// would lose its looks there.
    pub fn can_unfold(&self) -> bool {
        match (&self.quote_html, &self.quote_text) {
            (Some(h), _) if !self.plain => crate::rich::fits(h),
            (h, t) => t.as_ref().or(h.as_ref()).is_some_and(|t| t.len() < crate::rich::LONGEST),
        }
    }

    /// Makes it part of the text, under what's written, where it can be changed and answered in
    /// between.
    pub fn unfold(&mut self) {
        let (html, text) = (self.quote_html.take(), self.quote_text.take());
        let (mut quote, mut looks) = match (&html, &text) {
            (Some(h), _) if !self.plain => crate::rich::from_html(h),
            (_, Some(t)) => (t.trim_end().to_string(), Rich::default()),
            (Some(h), None) => (html_to_text(h), Rich::default()),
            _ => return,
        };
        self.without_strangers(&mut quote, &mut looks);
        looks.make_old(&quote);
        self.put_under(&quote, &looks, true, html, text);
    }

    fn put_under(&mut self, quote: &str, looks: &Rich, gap: bool, html: Option<String>, text: Option<String>) {
        self.show_quote = false;
        self.ui.history.each(|s| s.rich.append(&mut s.body, quote, looks, gap));
        self.rich.append(&mut self.body, quote, looks, gap);
        let print = self.rich.old_from(&self.body).map_or(0, |from| self.rich.print(&self.body, from, usize::MAX));
        self.unfolded = Some(Unfolded { print, html, text });
    }

    /// Takes it out of the text again.
    fn take_out(&mut self) {
        let cut = |body: &mut String, rich: &mut Rich| {
            if rich.old_from(body).is_some() {
                let n = above(body, rich).chars().count();
                rich.cut(body, n);
            }
        };
        self.ui.history.each(|s| cut(&mut s.body, &mut s.rich));
        cut(&mut self.body, &mut self.rich);
        self.unfolded = None;
    }

    /// The mail as it came, if it's in the text and still the same there.
    fn original(&self) -> Option<&Unfolded> {
        let u = self.unfolded.as_ref()?;
        let from = self.rich.old_from(&self.body)?;
        (self.rich.print(&self.body, from, usize::MAX) == u.print).then_some(u)
    }

    /// Copied text comes with pictures only if they're here: takes out the others.
    pub fn without_strangers(&self, text: &mut String, rich: &mut Rich) {
        for (i, p) in rich.pictures(text).into_iter().rev() {
            if !self.files.iter().any(|f| f.cid == p.cid) {
                rich.insert(text, (i, i + 1), "", &Rich::default());
            }
        }
    }

    /// "Plain text mode": only the text stays.
    pub fn flatten(&mut self) {
        self.rich.flatten(&mut self.body);
        if !above(&self.body, &self.rich).ends_with(&self.sig) {
            self.sig.clear();
        }
    }

    /// From a `mailto:` link, without the "mailto:".
    pub fn mailto(id: u64, info: &AccountInfo, rest: &str, sig: &str) -> Compose {
        let mut c = Compose::new(id, info, sig);
        let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
        let more = |p: &mut People, s: &str| parse_addresses(&pct(s)).into_iter().for_each(|a| p.add(a));
        more(&mut c.to, addr);
        for kv in query.replace("&amp;", "&").split('&') {
            let Some((k, v)) = kv.split_once('=') else { continue };
            match k.to_ascii_lowercase().as_str() {
                "to" => more(&mut c.to, v),
                "cc" => more(&mut c.cc, v),
                "bcc" => more(&mut c.bcc, v),
                "subject" => c.subject = pct(v),
                "body" => c.body = format!("{}{}", pct(v).replace("\r\n", "\n"), c.body),
                _ => {}
            }
        }
        c.show_cc = !c.cc.is_empty();
        c.show_bcc = !c.bcc.is_empty();
        c.focus = if c.to.is_empty() { 1 } else { 3 };
        c
    }

    pub fn reply(id: u64, info: &AccountInfo, m: &Message, kind: Kind, sig: &str) -> Compose {
        let mut c = Compose::new(id, info, sig);
        c.inline = true;
        c.thread = Some(m.thread_id.clone()).filter(|t| !t.is_empty());
        c.answers = m.id.clone();
        c.set_kind(m, kind);
        // (one that's still on its way has no name yet: then it's in the same row of messages)
        (c.in_reply_to, c.references) = (m.in_reply_to.clone(), m.references.clone());
        c.answers_to(Some(m));
        c
    }

    /// Says in its headers which message it answers.
    pub fn answers_to(&mut self, m: Option<&Message>) {
        if let Some(m) = m.filter(|m| !m.message_id.is_empty()) {
            self.in_reply_to = m.message_id.clone();
            self.references = format!("{} {}", m.references, m.message_id).trim().to_string();
        }
    }

    /// Makes it a reply, a reply to all or a forward of `m` (the menu next to its recipients
    /// changes that). What was written stays.
    pub fn set_kind(&mut self, m: &Message, kind: Kind) {
        let answer = |k: Kind| matches!(k, Kind::Reply | Kind::ReplyAll);
        // an answer to one or to all: only the people are others
        let same = answer(self.kind) && answer(kind);
        // the mail stays how it is if it was changed in the text, or answered in between
        let keep = same || self.rich.old_from(&self.body).is_some() && self.original().is_none();
        if !keep {
            self.take_out();
        }
        self.kind = kind;
        let me = self.from.email.clone();
        let own = |a: &Address| same_mailbox(&a.email, &me);
        self.to = People::default();
        self.cc = People::default();
        let (html, text) = body_of(m);
        let shown = cids(&html);
        if !same {
            // what the kind it was before brought along goes; files added by hand stay
            let there: Vec<String> = self.rich.pictures(&self.body).into_iter().map(|p| p.1.cid).collect();
            self.files.retain(|f| f.of != m.id || there.contains(&f.cid));
        }
        if kind == Kind::Forward {
            self.subject = re(&m.subject, "Fwd");
            let list = |l: &[Address], f: fn(&Address) -> String| l.iter().map(f).collect::<Vec<_>>().join(", ");
            let mut head = format!(
                "---------- Forwarded message ---------<br>From: <strong class=\"gmail_sendername\" dir=\"auto\">{}</strong> <span dir=\"auto\">{}</span><br>Date: {}<br>Subject: {}<br>To: {}<br>",
                crate::html::escape(&m.from.name),
                person_html(&Address { name: String::new(), email: m.from.email.clone() }),
                when(m.date),
                crate::html::escape(&m.subject),
                list(&m.to, person_html)
            );
            let mut head_text = format!("---------- Forwarded message ---------\nFrom: {}\nDate: {}\nSubject: {}\nTo: {}\n", person_text(&m.from), when(m.date), m.subject, list(&m.to, person_text));
            if !m.cc.is_empty() {
                head += &format!("Cc: {}<br>", list(&m.cc, person_html));
                head_text += &format!("Cc: {}\n", list(&m.cc, person_text));
            }
            if !keep {
                self.quote_html = Some(format!("<div class=\"gmail_quote gmail_quote_container\"><div dir=\"ltr\" class=\"gmail_attr\">{head}</div><br><br>{html}</div>"));
                self.quote_text = Some(format!("{head_text}\n\n{text}"));
            }
            self.focus = 1;
            // its files come along
            self.files.extend(m.attachments.iter().filter(|a| a.content_id.as_ref().is_none_or(|c| !shown.contains(c))).map(|a| Part { cid: String::new(), ..Part::of(&m.id, a) }));
        } else {
            self.subject = re(&m.subject, "Re");
            let primary: Vec<Address> = if own(&m.from) {
                m.to.clone()
            } else if !m.reply_to.is_empty() {
                m.reply_to.clone()
            } else {
                vec![m.from.clone()]
            };
            self.to = primary.into();
            if kind == Kind::ReplyAll {
                let there = self.to.clone();
                let cc: Vec<Address> = m.to.iter().chain(m.cc.iter()).filter(|a| !own(a) && a.email.contains('@') && !there.list.iter().any(|p| p.is(&a.email))).cloned().collect();
                self.cc = cc.into();
            }
            if !keep {
                self.quote_html = Some(format!(
                    "<div class=\"gmail_quote gmail_quote_container\"><div dir=\"ltr\" class=\"gmail_attr\">On {} {} wrote:<br></div><blockquote class=\"gmail_quote\" style=\"margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex\">{html}</blockquote></div>",
                    when(m.date),
                    person_html(&m.from)
                ));
                let quoted: String = text.lines().map(|l| if l.starts_with('>') { format!(">{l}\n") } else { format!("> {l}\n") }).collect();
                self.quote_text = Some(format!("On {} {} wrote:\n\n{quoted}", when(m.date), person_text(&m.from)));
                self.show_quote = false;
            }
            self.focus = 3;
        }
        if !keep {
            // pictures in the quoted text
            for a in &m.attachments {
                let cid = a.content_id.clone().filter(|c| shown.contains(c) && !self.files.iter().any(|f| f.cid == *c));
                self.files.extend(cid.map(|cid| Part { cid, ..Part::of(&m.id, a) }));
            }
            if kind == Kind::Forward {
                self.show_forwarded();
            }
        }
        self.show_cc = !self.cc.is_empty();
        self.show_bcc = !self.bcc.is_empty();
    }

    /// A forwarded mail is in sight from the start: in the text, if it can be.
    fn show_forwarded(&mut self) {
        if self.can_unfold() {
            self.unfold();
        } else {
            self.show_quote = true;
        }
    }

    pub fn from_draft(id: u64, info: &AccountInfo, m: &Message) -> Compose {
        let mut c = Compose::new(id, info, "");
        c.to = m.to.clone().into();
        c.cc = m.cc.clone().into();
        c.bcc = m.bcc.clone().into();
        c.show_cc = !c.cc.is_empty();
        c.show_bcc = !c.bcc.is_empty();
        c.subject = m.subject.clone();
        c.in_reply_to = if m.in_reply_to.is_empty() { m.references.split_whitespace().last().unwrap_or("").to_string() } else { m.in_reply_to.clone() };
        c.references = m.references.clone();
        let shown = m.html.as_deref().map(cids).unwrap_or_default();
        c.files = m
            .attachments
            .iter()
            .map(|a| {
                let cid = a.content_id.clone().filter(|c| shown.contains(c)).unwrap_or_default();
                Part { cid, of: String::new(), ..Part::of(&m.id, a) }
            })
            .collect();
        match &m.html {
            Some(h) => {
                let cut = h.find("<div class=\"gmail_quote").unwrap_or(h.len());
                let own = h[..cut].trim_end();
                let gap = own.strip_suffix("<br>").filter(|_| cut < h.len());
                let own = gap.unwrap_or(own);
                (c.body, c.rich) = crate::rich::from_html(own);
                c.source = Some((c.own_print(), own.to_string()));
                if cut < h.len() {
                    let q = h[cut..].to_string();
                    let text = html_to_text(&q);
                    let forward = text.lines().find(|l| !l.trim().is_empty()).is_some_and(crate::folds::forwarded);
                    c.kind = if forward { Kind::Forward } else { Kind::Reply };
                    if !forward && crate::folds::answered(&q) {
                        // (somebody wrote between its lines: that goes on there)
                        let (quote, looks) = crate::rich::from_html(&q);
                        c.put_under(&quote, &looks, gap.is_some(), Some(q), Some(text));
                    } else {
                        (c.quote_html, c.quote_text) = (Some(q), Some(text));
                        if forward {
                            c.show_forwarded();
                        }
                    }
                }
            }
            None => c.body = m.text.clone().unwrap_or_default().replace("\r\n", "\n").trim_end().to_string(),
        }
        if c.kind == Kind::New && !c.in_reply_to.is_empty() {
            c.kind = Kind::Reply;
        }
        if c.kind == Kind::Reply && !c.cc.is_empty() {
            c.kind = Kind::ReplyAll;
        }
        c.thread = (!m.thread_id.is_empty()).then(|| m.thread_id.clone());
        c.draft = Slot::of_message(&m.id);
        c.focus = if c.to.is_empty() {
            1
        } else if c.subject.trim().is_empty() {
            2
        } else {
            3
        };
        c
    }

    /// Changes when what's above the mail that's answered does.
    fn own_print(&self) -> u64 {
        self.rich.print(&self.body, 0, above(&self.body, &self.rich).chars().count())
    }

    /// Changes when anything does that goes into the mail.
    pub fn print(&self) -> u64 {
        let mut h = DefaultHasher::new();
        for p in [&self.to, &self.cc, &self.bcc] {
            p.all().iter().for_each(|a| (&a.name, &a.email).hash(&mut h));
            0u8.hash(&mut h);
        }
        (&self.from.name, &self.from.email, &self.subject, self.own_print(), &self.in_reply_to, &self.thread, self.plain).hash(&mut h);
        // the mail that's answered is the same whether it's in the text or not
        match (self.original(), self.rich.old_from(&self.body)) {
            (Some(u), _) => (&u.html, &u.text, self.gap()).hash(&mut h),
            (None, Some(from)) => (self.rich.print(&self.body, from, usize::MAX), self.gap()).hash(&mut h),
            (None, None) => (&self.quote_html, &self.quote_text, 2usize).hash(&mut h),
        }
        self.files.iter().for_each(|f| (f.id, &f.name, &f.cid, f.data.len()).hash(&mut h));
        h.finish()
    }

    pub fn is_blank(&self) -> bool {
        self.to.is_empty() && self.cc.is_empty() && self.bcc.is_empty() && self.subject.trim().is_empty() && self.written().trim().is_empty() && !self.files.iter().any(|f| f.is_file())
    }

    /// Nothing was written or attached since it opened (and nothing's about to be).
    pub fn untouched(&self) -> bool {
        self.dirty_since.is_none() && !self.saving && !self.draft.exists() && self.ui.loading == 0
    }

    pub fn everyone(&self) -> Vec<Address> {
        [self.to.all(), self.cc.all(), self.bcc.all()].concat()
    }

    /// Whether files still have to be downloaded (of a forwarded message or a draft).
    pub fn waiting(&self) -> bool {
        self.files.iter().any(|f| f.from.is_some())
    }

    /// How big it is, about.
    pub fn size(&self) -> usize {
        self.files.iter().map(|f| f.data.len().max(f.size as usize)).sum()
    }

    /// A file that was still missing arrived.
    pub fn got_file(&mut self, id: u64, bytes: Arc<Vec<u8>>) {
        if let Some(f) = self.files.iter_mut().find(|f| f.id == id) {
            f.size = bytes.len() as u64;
            f.data = bytes;
            f.from = None;
        }
    }

    /// What was written above the mail that's answered, with its looks.
    fn own(&self) -> (String, Rich) {
        self.rich.part(&self.body, 0, above(&self.body, &self.rich).chars().count())
    }

    /// ... and how many lines end between the two: with two there's an empty one.
    fn gap(&self) -> usize {
        let from = self.rich.old_from(&self.body).unwrap_or(0);
        from - above(&self.body, &self.rich).chars().count().min(from)
    }

    /// All of it as HTML: what was written, and the mail quoted under it.
    pub fn html(&self) -> String {
        let own = match &self.source {
            Some((print, html)) if *print == self.own_print() => html.clone(),
            _ => {
                let (text, rich) = self.own();
                format!("<div dir=\"auto\">{}</div>", rich.html(&text))
            }
        };
        let Some(from) = self.rich.old_from(&self.body) else {
            return match &self.quote_html {
                Some(q) => format!("{own}<br>{q}"),
                None => own,
            };
        };
        let quote = self.original().and_then(|u| u.html.clone()).unwrap_or_else(|| {
            let (text, rich) = self.rich.part(&self.body, from, usize::MAX);
            rich.html(&text)
        });
        match self.gap() {
            0 => quote,
            1 => own + &quote,
            _ => format!("{own}<br>{quote}"),
        }
    }

    /// The same for programs that show no looks.
    fn text(&self) -> String {
        let own = || {
            let (text, rich) = self.own();
            rich.plain(&text)
        };
        match (&self.quote_text, self.original().and_then(|u| u.text.as_ref())) {
            (Some(q), _) => format!("{}\n\n{q}", own()),
            (None, Some(q)) => own() + &"\n".repeat(self.gap()) + q,
            _ => self.rich.plain(&self.body),
        }
    }

    pub fn outgoing(&self) -> Outgoing {
        Outgoing {
            from: self.from.clone(),
            to: self.to.all(),
            cc: self.cc.all(),
            bcc: self.bcc.all(),
            subject: self.subject.clone(),
            html: (!self.plain).then(|| self.html()),
            text: self.text(),
            in_reply_to: self.in_reply_to.clone(),
            references: self.references.clone(),
            files: self.files.clone(),
            reaction: self.reaction.clone(),
            calendar: self.calendar.clone(),
        }
    }

    /// The same for keeping it as a draft: Gmail refuses one with an address that isn't one, so
    /// what's half typed stays on this PC.
    pub fn as_draft(&self) -> Outgoing {
        let mut o = self.outgoing();
        for p in [&mut o.to, &mut o.cc, &mut o.bcc] {
            p.retain(Address::valid);
        }
        o
    }

    /// It as a message, the way it'll be in the conversation once it's sent.
    pub fn as_message(&self, id: &str) -> Message {
        let html = self.html();
        let shown = cids(&html);
        let shown_files = self.files.iter().filter(|f| f.is_file() || shown.contains(&f.cid));
        Message {
            id: id.to_string(),
            thread_id: self.thread.clone().unwrap_or_default(),
            labels: vec![crate::model::SENT.into()],
            from: self.from.clone(),
            to: self.to.all(),
            cc: self.cc.all(),
            bcc: self.bcc.all(),
            subject: self.subject.clone(),
            date: chrono::Utc::now().timestamp_millis(),
            snippet: self.snippet(),
            text: Some(self.text()),
            attachments: shown_files
                .map(|f| crate::model::Attachment {
                    // (whoever wants its bytes gets them from here: see App::part_of)
                    id: f.id.to_string(),
                    filename: f.name.clone(),
                    mime: f.mime.clone(),
                    size: f.size.max(f.data.len() as u64),
                    content_id: (!f.is_file()).then(|| f.cid.clone()),
                    inline: !f.is_file(),
                    data: None,
                    charset: String::new(),
                })
                .collect(),
            html: (!self.plain).then_some(html),
            in_reply_to: self.in_reply_to.clone(),
            references: self.references.clone(),
            reaction: self.reaction.clone(),
            ..Default::default()
        }
    }

    /// The start of the text, for lists.
    pub fn snippet(&self) -> String {
        let own = self.written();
        let text = if own.trim().is_empty() { self.text() } else { own };
        text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| *c != '\u{fffc}').take(200).collect()
    }

    /// Who it goes to, for lists ("Dana, Ron").
    pub fn to_names(&self) -> String {
        self.everyone().iter().map(|a| a.display()).collect::<Vec<_>>().join(", ")
    }

    pub fn title(&self) -> String {
        if !self.subject.trim().is_empty() {
            return self.subject.clone();
        }
        match self.kind {
            Kind::New => "New Message".into(),
            Kind::Forward => "Forward".into(),
            _ => "Reply".into(),
        }
    }

    /// Downloads the files a forwarded message or reopened draft still lacks.
    pub fn finish_files(&mut self, api: &Api) -> Result<(), String> {
        while let Some(f) = self.files.iter().find(|f| f.from.is_some()).cloned() {
            let (msg, att) = f.from.clone().unwrap_or_default();
            match api.attachment(&msg, &att) {
                Ok(b) => self.got_file(f.id, Arc::new(b)),
                Err(e) if crate::api::is_temporary(&e) || crate::outbox::signed_out(&e) => return Err(e),
                // a picture in the quoted mail that's gone is no reason not to send
                Err(_) if !f.is_file() => self.files.retain(|x| x.id != f.id),
                Err(e) => return Err(format!("\"{}\" couldn't be downloaded ({e})", f.name)),
            }
        }
        Ok(())
    }
}

/// %-codes in a mailto: link. (A plus is just a plus there.)
fn pct(s: &str) -> String {
    String::from_utf8_lossy(&crate::mime::percent_decode(s)).into_owned()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::model::Attachment;

    pub fn me() -> AccountInfo {
        AccountInfo { email: "dana.levi@gmail.com".into(), name: "Dana Levi".into(), ..Default::default() }
    }

    fn emails(p: &People) -> Vec<&str> {
        p.list.iter().map(|a| a.email.as_str()).collect()
    }

    fn mail() -> Message {
        let a = |n: &str, e: &str| Address { name: n.into(), email: e.into() };
        Message {
            id: "m1".into(),
            thread_id: "t1".into(),
            from: a("Levi, Ron", "ron@x.com"),
            to: vec![a("", "danalevi+work@gmail.com"), a("עו\"ד כהן", "cohen@x.com")],
            cc: vec![a("", "all@x.com"), a("", "RON@x.com")],
            subject: "Plan".into(),
            date: 1_798_000_000_000,
            message_id: "<b@x>".into(),
            references: "<a@x>".into(),
            html: Some("<style>p{margin:0}</style><p>Hi<img src=\"cid:p1@x\"></p>".into()),
            text: Some("Hi\r\n> older".into()),
            attachments: vec![
                Attachment { id: "A".into(), filename: "image001.png".into(), mime: "image/png".into(), size: 5, content_id: Some("p1@x".into()), inline: true, data: None, charset: String::new() },
                Attachment { id: "B".into(), filename: "plan.pdf".into(), mime: "application/pdf".into(), size: 9, content_id: Some("f_1".into()), inline: false, data: None, charset: String::new() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn replies() {
        let c = Compose::reply(1, &me(), &mail(), Kind::Reply, "");
        assert_eq!((emails(&c.to), emails(&c.cc)), (vec!["ron@x.com"], vec![]));
        assert_eq!((c.subject.as_str(), c.in_reply_to.as_str(), c.references.as_str()), ("Re: Plan", "<b@x>", "<a@x> <b@x>"));
        // its picture comes along for the quote, its file doesn't
        assert_eq!(c.files.iter().map(|f| (f.cid.as_str(), f.from.clone().unwrap().1)).collect::<Vec<_>>(), [("p1@x", "A".to_string())]);
        assert!(c.quote_html.as_ref().unwrap().contains("Levi, Ron &lt;<a href=\"mailto:ron@x.com\">ron@x.com</a>&gt; wrote:<br>"));
        assert!(c.quote_html.as_ref().unwrap().contains("<p style=\"margin:0\">Hi<img"), "{:?}", c.quote_html);
        assert!(c.quote_text.as_ref().unwrap().ends_with("wrote:\n\n> Hi\n>> older\n"));

        // everyone but the user, however their address is written
        let c = Compose::reply(1, &me(), &mail(), Kind::ReplyAll, "");
        assert_eq!((emails(&c.to), emails(&c.cc), c.show_cc), (vec!["ron@x.com"], vec!["cohen@x.com", "all@x.com"], true));
        // answering their own mail goes to the same people again
        let mut own = mail();
        own.from.email = "Dana.Levi@gmail.com".into();
        own.to.remove(0);
        assert_eq!(emails(&Compose::reply(1, &me(), &own, Kind::Reply, "").to), ["cohen@x.com"]);
        let mut list = mail();
        list.reply_to = vec![Address { name: String::new(), email: "list@x.com".into() }];
        assert_eq!(emails(&Compose::reply(1, &me(), &list, Kind::Reply, "").to), ["list@x.com"]);
    }

    #[test]
    fn forwards_and_changes_of_mind() {
        let mut c = Compose::reply(1, &me(), &mail(), Kind::Forward, "");
        assert!(c.to.is_empty() && c.subject == "Fwd: Plan");
        assert_eq!(c.files.iter().map(|f| (f.name.as_str(), f.is_file())).collect::<Vec<_>>(), [("plan.pdf", true), ("image001.png", false)]);
        // the mail is in the text already, where it can be changed; as long as it isn't it goes on as it came
        let q = c.html();
        assert!(q.contains("Cc: &lt;<a href=\"mailto:all@x.com\"") && q.contains("<p style=\"margin:0\">Hi<img src=\"cid:p1@x\">") && !q.contains("ago)"), "{q}");
        assert!(c.body.starts_with("\n\n---------- Forwarded message ---------\nFrom: Levi, Ron <ron@x.com>\nDate: ") && c.body.ends_with("\n\n\nHi\u{fffc}"), "{:?}", c.body);
        // to a reply and back: what was written and attached by hand stays, once
        write(&mut c, 0, "see this");
        c.files.push(Part::new("mine.txt", "text/plain", b"x".to_vec()));
        c.files.iter_mut().filter(|f| f.of == "m1").for_each(|f| {
            f.from = None; // (downloaded meanwhile)
            f.data = Arc::new(vec![1]);
        });
        c.set_kind(&mail(), Kind::Reply);
        assert_eq!((c.body.as_str(), emails(&c.to), c.subject.as_str()), ("see this", vec!["ron@x.com"], "Re: Plan"));
        assert_eq!(c.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["mine.txt", "image001.png"]);
        c.set_kind(&mail(), Kind::Forward);
        assert_eq!(c.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["mine.txt", "plan.pdf", "image001.png"]);
        assert!(c.body.starts_with("see this\n\n---------- Forwarded") && c.body.matches("Forwarded message").count() == 1, "{:?}", c.body);
    }

    /// Types `s` at `at`, as the text box would.
    fn write(c: &mut Compose, at: usize, s: &str) -> usize {
        let mut cur = at;
        for ch in s.chars() {
            let old = c.body.clone();
            let byte = old.char_indices().nth(cur).map_or(old.len(), |x| x.0);
            c.body.insert(byte, ch);
            cur = c.rich.edited(&old, &mut c.body, Some(cur + 1)).unwrap_or(cur + 1);
        }
        cur
    }

    fn at(c: &Compose, s: &str) -> usize {
        c.body[..c.body.find(s).unwrap()].chars().count()
    }

    /// A mail with two questions in it.
    fn questions() -> Message {
        Message { html: Some("<div dir=\"ltr\">When?<div>Where <b>exactly</b>?</div></div>".into()), text: Some("When?\r\nWhere exactly?".into()), attachments: vec![], ..mail() }
    }

    #[test]
    fn the_answered_mail_in_the_text() {
        let mut c = Compose::reply(1, &me(), &questions(), Kind::Reply, "Dana");
        write(&mut c, 0, "Hi");
        let (html, text, print) = (c.html(), c.outgoing().text, c.print());
        assert!(html.starts_with("<div dir=\"auto\"><div>Hi</div>") && html.contains("<b>exactly</b>") && !c.body.contains("When?"));
        assert!(text.starts_with("Hi\n\n-- \nDana\n\nOn ") && text.ends_with("wrote:\n\n> When?\n> Where exactly?\n"), "{text}");
        assert!(c.can_unfold());
        c.unfold();
        // in sight, and still the same mail
        assert!(c.body.starts_with("Hi\n\n-- \nDana\n\nOn ") && c.body.ends_with(" wrote:\nWhen?\nWhere exactly?"), "{:?}", c.body);
        assert_eq!((c.html(), c.outgoing().text, c.print()), (html, text, print));
        assert_eq!((c.quote_html.is_none(), c.show_quote, c.can_unfold()), (true, false, false));
        // the signature and what was written know where they end
        assert_eq!((c.own_text(), c.signed(), c.written().as_str(), c.snippet().as_str()), ("Hi\n\n", true, "Hi\n\n", "Hi"));
        c.set_signature("Work\nPhone");
        assert!(c.body.starts_with("Hi\n\n-- \nWork\nPhone\n\nOn "), "{:?}", c.body);
        c.set_signature("");
        assert!(c.body.starts_with("Hi\n\nOn ") && !c.signed(), "{:?}", c.body);
        c.set_signature("Dana");
        assert_eq!((c.print(), c.rich.at.len()), (print, c.body.chars().count()));
        // a copy on disk brings it back the same
        let back: Compose = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.html(), back.print()), (c.html(), print));
        // the empty line above it taken out: it's gone from the mail, too
        let line = at(&c, "On ") - 1;
        let old = c.body.clone();
        let byte = old.char_indices().nth(line).unwrap().0;
        c.body.remove(byte);
        c.rich.edited(&old, &mut c.body, Some(line));
        assert!(c.html().contains("Dana</div></div><div class=\"gmail_quote gmail_quote_container\">"), "{}", c.html());
        assert!(c.outgoing().text.contains("Dana\nOn ") && c.print() != print);
    }

    #[test]
    fn answers_in_between() {
        let mut c = Compose::reply(1, &me(), &questions(), Kind::ReplyAll, "");
        write(&mut c, 0, "See below.");
        c.unfold();
        let k = at(&c, "When?") + 5;
        let k = write(&mut c, k, "\nMonday, plan attached");
        assert_eq!(c.own_parts(), [(0, 10), (k - 21, k)]);
        assert_eq!(c.written(), "See below.\nMonday, plan attached");
        assert_eq!(mentions_attachment(&c.written()), Some("attached".into()));
        let html = c.html();
        assert!(html.contains("<div>When?</div></blockquote></div><div>Monday, plan attached</div><div class=\"gmail_quote gmail_quote_container\"><blockquote"), "{html}");
        assert!(html.contains("<div>Where <b>exactly</b>?</div>") && html.matches("gmail_attr").count() == 1);
        assert!(c.outgoing().text.ends_with("wrote:\n> When?\nMonday, plan attached\n> Where exactly?"), "{}", c.outgoing().text);
        // everybody sees the answer: nothing of it is behind "•••"
        let doc = crate::html::without_quotes(&html, crate::folds::Sort::Answer, "").unwrap_or_default();
        assert!(doc.contains("Monday, plan attached") && doc.contains("When?"), "{doc}");
        // the draft of it opens as it was, and what isn't touched stays as it was sent
        let m = Message { id: "d1".into(), html: Some(html.clone()), text: Some(c.outgoing().text), subject: "Re: Plan".into(), in_reply_to: "<b@x>".into(), labels: vec!["DRAFT".into()], ..Default::default() };
        let mut d = Compose::from_draft(2, &me(), &m);
        assert_eq!((d.kind, d.body.as_str(), d.quote_html.is_none()), (Kind::Reply, c.body.as_str(), true));
        assert_eq!((d.own_parts(), d.html()), (c.own_parts(), html));
        let k = at(&d, "Monday") + 6;
        write(&mut d, k, " 10:00");
        assert!(d.html().contains("<div>Monday 10:00, plan attached</div><div class=\"gmail_quote"), "{}", d.html());
        // one without answers in it is behind "•••" again
        let c = Compose::reply(1, &me(), &questions(), Kind::Reply, "");
        let d = Compose::from_draft(2, &me(), &Message { html: Some(c.html()), ..m });
        assert!(d.quote_html.is_some() && d.body.is_empty() && !d.show_quote);
    }

    #[test]
    fn another_kind_with_the_mail_in_the_text() {
        // one or all: it stays
        let mut c = Compose::reply(1, &me(), &questions(), Kind::Reply, "");
        write(&mut c, 0, "Hi");
        c.unfold();
        let body = c.body.clone();
        c.set_kind(&questions(), Kind::ReplyAll);
        assert_eq!((c.body.as_str(), c.quote_html.is_none(), emails(&c.cc)), (body.as_str(), true, vec!["cohen@x.com", "all@x.com"]));
        // a forward has another head, and only that
        c.set_kind(&questions(), Kind::Forward);
        assert!(c.body.starts_with("Hi\n\n---------- Forwarded") && !c.body.contains("wrote:") && c.body.matches("When?").count() == 1, "{:?}", c.body);
        c.set_kind(&questions(), Kind::Reply);
        assert!(c.body == "Hi" && c.quote_html.as_ref().unwrap().contains("wrote:"), "{:?}", c.body);
        // taken out by hand it doesn't come back with the others
        (c.quote_html, c.quote_text) = (None, None);
        c.set_kind(&questions(), Kind::ReplyAll);
        assert!(c.quote_html.is_none() && c.body == "Hi");
        // answered in between: nothing of that may get lost, and there's no second one under it
        let mut c = Compose::reply(1, &me(), &mail(), Kind::Reply, "");
        c.unfold();
        let k = at(&c, "Hi") + 2;
        write(&mut c, k, "\nyes");
        let body = c.body.clone();
        c.set_kind(&mail(), Kind::Forward);
        assert_eq!((c.body.as_str(), c.quote_html.is_none(), c.subject.as_str()), (body.as_str(), true, "Fwd: Plan"));
        // (its picture is still there, once, and the files of a forwarded mail came along)
        assert_eq!(c.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["image001.png", "plan.pdf"]);
        c.set_kind(&mail(), Kind::Reply);
        assert_eq!((c.body.as_str(), c.files.len()), (body.as_str(), 1));
    }

    #[test]
    fn forwarded_mail_that_was_changed() {
        let mut c = Compose::reply(1, &me(), &questions(), Kind::Forward, "");
        let k = at(&c, "When?");
        write(&mut c, k, "FYI ");
        let html = c.html();
        assert!(html.contains("<div>FYI When?</div>") && html.contains("---------- Forwarded message ---------"), "{html}");
        // it opens like that again
        let d = Compose::from_draft(2, &me(), &Message { id: "d".into(), html: Some(html), subject: "Fwd: Plan".into(), ..Default::default() });
        assert_eq!((d.kind, d.body.as_str()), (Kind::Forward, c.body.as_str()));
        // a mail that quotes a forwarded one is still an answer
        let fwd = Message { html: Some(c.html()), text: None, ..questions() };
        let r = Compose::reply(1, &me(), &fwd, Kind::Reply, "");
        assert_eq!(Compose::from_draft(2, &me(), &Message { html: Some(r.html()), ..Default::default() }).kind, Kind::Reply);
        // one that's made of tables is shown as it is, under the text
        let news = Message { html: Some("<table><tr><td>News</td></tr></table>".into()), ..questions() };
        let c = Compose::reply(1, &me(), &news, Kind::Forward, "");
        assert_eq!((c.body.as_str(), c.show_quote, c.quote_html.is_some()), ("", true, true));
    }

    #[test]
    fn undo_keeps_the_answered_mail() {
        let mut c = Compose::reply(1, &me(), &questions(), Kind::Reply, "");
        let note = |c: &mut Compose, t: f64| {
            let n = c.body.chars().count();
            let (body, rich) = (c.body.clone(), c.rich.clone());
            c.ui.history.note(&body, &rich, (n, n), t);
        };
        note(&mut c, 0.0);
        write(&mut c, 0, "one");
        note(&mut c, 1.0);
        write(&mut c, 3, " two");
        note(&mut c, 9.0);
        c.unfold();
        note(&mut c, 9.1);
        // (that it came into the text is nothing to undo)
        let s = c.ui.history.undo().unwrap();
        assert!(s.body.starts_with("one\n\nOn ") && s.body.ends_with("Where exactly?"), "{:?}", s.body);
        (c.body, c.rich) = (s.body, s.rich);
        assert!(c.html().contains("<div dir=\"ltr\">When?<div>Where <b>"), "still as it came: {}", c.html());
        let s = c.ui.history.undo().unwrap();
        assert!(s.body.starts_with("\n\nOn ") && c.ui.history.undo().is_none());
    }

    #[test]
    fn without_any_looks() {
        let mut c = Compose::reply(1, &me(), &questions(), Kind::Reply, "Dana");
        write(&mut c, 0, "Hi");
        c.unfold();
        c.plain = true;
        c.flatten();
        assert!(c.body.starts_with("Hi\n\n-- \nDana\n\nOn ") && c.body.ends_with("wrote:\n> When?\n> Where exactly?"), "{:?}", c.body);
        assert_eq!((c.signed(), c.written().as_str(), c.outgoing().html, c.outgoing().text.as_str()), (true, "Hi\n\n", None, c.body.as_str()));
        assert_eq!(c.as_message("x").html, None);
        // from the start
        let mut c = Compose::reply(1, &me(), &questions(), Kind::Reply, "");
        c.plain = true;
        let text = c.outgoing().text;
        c.unfold();
        assert_eq!((c.outgoing().text, c.body.trim_start().starts_with("On ")), (text, true));
    }

    #[test]
    fn links_to_write_to_someone() {
        let c = Compose::mailto(1, &me(), "ron+news@x.com,%22Levi%2C%20Dana%22%20%3Cdana@x.com%3E?subject=Stop%20it+please&cc=a@b.com&body=line%0D%0Atwo", "");
        assert_eq!(emails(&c.to), ["ron+news@x.com", "dana@x.com"]);
        assert_eq!(c.to.list[1].name, "Levi, Dana");
        assert_eq!((c.subject.as_str(), c.body.as_str(), emails(&c.cc), c.show_cc), ("Stop it+please", "line\ntwo", vec!["a@b.com"], true));
    }

    #[test]
    fn copies_from_before_can_be_read() {
        // a copy on disk written by 0.3
        let old = r#"{"id":3,"kind":"Reply","from":{"name":"Me","email":"me@x.com"},"to":"\"Levi, Ron\" <r@y.com>, d@x.com, ","cc":"","bcc":"","show_cc":false,"subject":"S","body":"B","rich":{"at":[1],"links":[],"typing":null},"sig":"","files":[["a.txt","text/plain","aGk="]],"missing":[],"thread":"t","in_reply_to":"","references":"","quote_html":null,"quote_text":null,"minimized":false,"maximized":false,"inline":true,"draft_id":"r123","dirty_since":1.5,"saving":true,"saved_note":"","focus":0,"show_quote":false,"closing":false,"key":"abc"}"#;
        let c: Compose = serde_json::from_str(old).unwrap();
        assert_eq!(emails(&c.to), ["r@y.com", "d@x.com"]);
        assert_eq!((c.files[0].name.as_str(), &c.files[0].data[..]), ("a.txt", &b"hi"[..]));
        assert_eq!(c.draft.get().unwrap().id, "r123");
        assert!(!c.saving && c.out.is_none());
        // and one written now reads back the same
        let c2: Compose = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((&c2.to, &c2.key, c2.draft.get()), (&c.to, &c.key, c.draft.get()));
    }

    #[test]
    fn signatures() {
        let mut c = Compose::new(1, &me(), "Dana\nLevi");
        c.body.insert_str(0, "Hi Ron,");
        assert_eq!(c.own_text(), "Hi Ron,\n\n");
        c.set_signature("Work");
        assert_eq!(c.body, "Hi Ron,\n\n-- \nWork");
        c.set_signature("");
        assert_eq!(c.body, "Hi Ron,");
        c.set_signature("Dana");
        assert_eq!((c.body.as_str(), c.own_text()), ("Hi Ron,\n\n-- \nDana", "Hi Ron,\n\n"));
        assert_eq!(c.rich.at.len(), c.body.chars().count());
    }

    #[test]
    fn everything_typed_counts() {
        let mut p = People::from(vec![Address { name: String::new(), email: "a@x.com".into() }]);
        p.typing = "A@x.com b@x.com".into();
        assert_eq!(p.all().iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["a@x.com", "b@x.com"]);
        p.typing = "nonsense".into();
        assert!(!p.all()[1].valid());
        // a draft goes without that (Gmail wouldn't take it), a mail doesn't
        let mut c = Compose::new(1, &me(), "");
        c.to = p;
        assert_eq!((c.as_draft().to.len(), c.outgoing().to.len()), (1, 2));
    }

    #[test]
    fn attachment_words() {
        assert_eq!(mentions_attachment("Please find ATTACHED the plan"), Some("attached".into()));
        assert_eq!(mentions_attachment("שלום, מצ\"ב הקובץ"), Some("מצ\"ב".into()));
        assert_eq!(mentions_attachment("הקובץ המצורף"), Some("המצורף".into()));
        assert_eq!(mentions_attachment("nothing here"), None);
    }
}
