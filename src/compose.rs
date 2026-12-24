//! Writing mail: the "New Message" windows at the bottom right, and replies inside the open
//! conversation.

use crate::app::{Act, App, Popup, now};
use crate::bidi::Tip;
use crate::config::AccountInfo;
use crate::model::{Address, Message, long_date};
use crate::theme::{bold, font, icon, icon_font};
use crate::widgets::{icon_btn, pill};
use crate::mail::{Account, Ev};
use crate::rich::{BOLD, ITALIC, Rich, STRIKE, UNDERLINE};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, RichText, Sense, Stroke, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Kind {
    New,
    Reply,
    ReplyAll,
    Forward,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Compose {
    pub id: u64,
    pub kind: Kind,
    pub from: Address,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub show_cc: bool,
    pub subject: String,
    pub body: String,
    /// bold, links, lists… of the body
    pub rich: Rich,
    /// the signature put under the text
    pub sig: String,
    #[serde(with = "b64_files")]
    pub files: Vec<(String, String, Vec<u8>)>,
    /// forwarded attachments still to download: (message, attachment id, file name)
    pub missing: Vec<(String, String, String)>,
    pub thread: Option<String>,
    pub in_reply_to: String,
    pub references: String,
    pub quote_html: Option<String>,
    pub quote_text: Option<String>,
    pub minimized: bool,
    pub maximized: bool,
    /// shown inside the open conversation instead of as a window
    pub inline: bool,
    pub draft_id: Option<String>,
    pub dirty_since: Option<f64>,
    pub saving: bool,
    pub saved_note: String,
    pub focus: u8,
    pub show_quote: bool,
    /// closed by the user; goes away once its draft is saved
    pub closing: bool,
    /// names this message's safety copy on disk (see [`keep`])
    pub key: String,
    /// the safety copy has the current text
    #[serde(skip)]
    pub kept: bool,
    /// the suggestion list under To (1), Cc (2) or Bcc (3), and its highlighted row
    #[serde(skip)]
    pub sugg: Option<(u8, usize)>,
    /// frames left in which to scroll the reply into view
    #[serde(skip)]
    pub reveal: u8,
    #[serde(skip)]
    pub body_id: Option<Id>,
    #[serde(skip)]
    last_cursor: usize,
}

/// Attachments in the safety copy: base64 instead of lists of numbers.
mod b64_files {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    type Files = Vec<(String, String, Vec<u8>)>;
    pub fn serialize<S: Serializer>(f: &Files, s: S) -> Result<S::Ok, S::Error> {
        f.iter().map(|(n, m, d)| (n, m, base64::engine::general_purpose::STANDARD.encode(d))).collect::<Vec<_>>().serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Files, D::Error> {
        let v: Vec<(String, String, String)> = Deserialize::deserialize(d)?;
        Ok(v.into_iter().map(|(n, m, d)| (n, m, base64::engine::general_purpose::STANDARD.decode(d).unwrap_or_default())).collect())
    }
}

/// Gmail's limit for one message's attachments.
const MAX_FILES: usize = 25 * 1024 * 1024;

/// Safety copies of messages that aren't saved in Gmail yet, so closing the app, a crash or
/// being offline can't lose one. Written a moment after typing, removed once Gmail has it.
pub mod keep {
    use super::Compose;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::sync::mpsc::{Sender, channel};

    enum Job {
        Save(Box<Compose>),
        Remove(String),
        Flush(Sender<()>),
    }

    fn dir() -> PathBuf {
        let demo = std::env::args().any(|a| a == "--demo");
        crate::config::data_dir().join(if demo { "unsaved-demo" } else { "unsaved" })
    }

    /// One thread does all the writing, so a removal never overtakes the write before it.
    fn jobs() -> &'static Sender<Job> {
        static TX: OnceLock<Sender<Job>> = OnceLock::new();
        TX.get_or_init(|| {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                for j in rx {
                    match j {
                        Job::Save(c) => {
                            let _ = std::fs::create_dir_all(dir());
                            if let Ok(s) = serde_json::to_string(&c) {
                                crate::config::write_atomic(&dir().join(format!("{}.json", c.key)), s);
                            }
                        }
                        Job::Remove(k) => {
                            let _ = std::fs::remove_file(dir().join(format!("{k}.json")));
                        }
                        Job::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            });
            tx
        })
    }

    pub fn save(c: &Compose) {
        let _ = jobs().send(Job::Save(Box::new(c.clone())));
    }

    pub fn remove(key: &str) {
        let _ = jobs().send(Job::Remove(key.to_string()));
    }

    /// Waits until everything asked for is on disk.
    pub fn flush() {
        let (tx, rx) = channel();
        let _ = jobs().send(Job::Flush(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(20));
    }

    /// What was left from last time.
    pub fn load() -> Vec<Compose> {
        let Ok(files) = std::fs::read_dir(dir()) else { return vec![] };
        files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json")).filter_map(|f| serde_json::from_str(&std::fs::read_to_string(f.path()).ok()?).ok()).collect()
    }
}

/// Downloads the attachments a forwarded message or reopened draft still lacks.
pub fn finish_files(api: &crate::api::Api, c: &mut Compose) -> Result<(), String> {
    while let Some((msg, att, name)) = c.missing.first().cloned() {
        let bytes = api.attachment(&msg, &att).map_err(|e| format!("\"{name}\" couldn't be downloaded ({e})"))?;
        c.got_file(&name, bytes);
        c.missing.remove(0);
    }
    Ok(())
}

/// Sends a message with everything that belongs to it, or says why not (nothing is sent then).
pub fn deliver(api: &crate::api::Api, c: &mut Compose) -> Result<(), String> {
    finish_files(api, c)?;
    api.send(&crate::mime::build(&c.outgoing()), c.thread.as_deref())?;
    if let Some(d) = c.draft_id.take() {
        let _ = api.delete_draft(&d);
    }
    Ok(())
}

/// Saves a message as a draft in Gmail.
pub fn store(api: &crate::api::Api, c: &mut Compose) -> Result<(), String> {
    finish_files(api, c)?;
    c.draft_id = Some(api.save_draft(c.draft_id.as_deref(), &crate::mime::build(&c.outgoing()), c.thread.as_deref())?);
    Ok(())
}

/// Does the text talk about an attachment?
fn mentions_attachment(body: &str) -> bool {
    const EN: [&str; 4] = ["attached", "attachment", "attachments", "attaching"];
    const HE: [&str; 7] = ["מצורף", "מצורפת", "מצורפים", "מצורפות", "צירפתי", "מצ\"ב", "מצ״ב"];
    let b = body.to_lowercase();
    b.split(|c: char| !c.is_alphanumeric() && c != '"' && c != '״').any(|w| EN.contains(&w) || HE.contains(&w) || w.strip_prefix(['ה', 'ב', 'ו']).is_some_and(|w| HE.contains(&w)))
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

impl Compose {
    pub fn new(id: u64, info: &AccountInfo, sig: &str) -> Compose {
        Compose {
            id,
            kind: Kind::New,
            from: Address { name: info.name.clone(), email: info.email.clone() },
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            show_cc: false,
            subject: String::new(),
            body: if sig.is_empty() { String::new() } else { format!("\n\n-- \n{sig}") },
            rich: Rich::default(),
            sig: sig.to_string(),
            files: vec![],
            missing: vec![],
            thread: None,
            in_reply_to: String::new(),
            references: String::new(),
            quote_html: None,
            quote_text: None,
            minimized: false,
            maximized: false,
            inline: false,
            draft_id: None,
            dirty_since: None,
            saving: false,
            saved_note: String::new(),
            focus: 1,
            show_quote: false,
            closing: false,
            key: {
                let mut b = [0u8; 8];
                let _ = getrandom::fill(&mut b);
                b.iter().map(|x| format!("{x:02x}")).collect()
            },
            kept: false,
            sugg: None,
            reveal: 0,
            body_id: None,
            last_cursor: 0,
        }
    }

    /// Something changed at `t`: save the draft (and the safety copy) soon.
    pub fn touch(&mut self, t: f64) {
        self.dirty_since = Some(t);
        self.kept = false;
    }

    /// A still missing attachment arrived.
    pub fn got_file(&mut self, name: &str, bytes: Vec<u8>) {
        if let Some(f) = self.files.iter_mut().find(|f| f.0 == name && f.2.is_empty()) {
            f.2 = bytes;
        }
    }

    /// The text without the signature.
    fn own_text(&self) -> &str {
        if self.sig.is_empty() { &self.body } else { self.body.strip_suffix(&format!("-- \n{}", self.sig)).unwrap_or(&self.body) }
    }

    pub fn mailto(id: u64, info: &AccountInfo, rest: &str) -> Compose {
        let mut c = Compose::new(id, info, "");
        let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
        c.to = pct(addr);
        for kv in query.split('&') {
            if let Some((k, v)) = kv.split_once('=') {
                match k.to_ascii_lowercase().as_str() {
                    "subject" => c.subject = pct(v),
                    "body" => c.body = pct(v),
                    "cc" => {
                        c.cc = pct(v);
                        c.show_cc = true
                    }
                    "bcc" => {
                        c.bcc = pct(v);
                        c.show_cc = true
                    }
                    _ => {}
                }
            }
        }
        c.focus = if c.to.is_empty() { 1 } else { 3 };
        c
    }

    pub fn reply(id: u64, info: &AccountInfo, m: &Message, kind: Kind, sig: &str) -> Compose {
        let mut c = Compose::new(id, info, sig);
        c.kind = kind;
        c.inline = true;
        c.thread = Some(m.thread_id.clone());
        let me = info.email.to_lowercase();
        let from_me = m.from.email.to_lowercase() == me;
        match kind {
            Kind::Reply | Kind::ReplyAll => {
                c.subject = re(&m.subject, "Re");
                c.in_reply_to = m.message_id.clone();
                c.references = format!("{} {}", m.references, m.message_id).trim().to_string();
                let primary: Vec<Address> = if from_me { m.to.clone() } else if !m.reply_to.is_empty() { m.reply_to.clone() } else { vec![m.from.clone()] };
                c.to = primary.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ");
                if kind == Kind::ReplyAll {
                    let mut cc: Vec<String> = vec![];
                    for a in m.to.iter().chain(m.cc.iter()) {
                        let e = a.email.to_lowercase();
                        if e != me && !primary.iter().any(|p| p.email.to_lowercase() == e) && !cc.iter().any(|x| x.to_lowercase().contains(&e)) {
                            cc.push(a.full());
                        }
                    }
                    if !cc.is_empty() {
                        c.cc = cc.join(", ");
                        c.show_cc = true;
                    }
                }
                let who = crate::html::escape(&m.from.full());
                let when = crate::model::local(m.date).format("%a, %b %-d, %Y at %-I:%M %p").to_string();
                let inner = match (&m.html, &m.text) {
                    (Some(h), _) => h.clone(),
                    (None, Some(t)) => crate::mime::text_to_html(t),
                    _ => String::new(),
                };
                c.quote_html = Some(format!(
                    "<div class=\"gmail_quote\"><div dir=\"ltr\" class=\"gmail_attr\">On {when}, {who} wrote:<br></div><blockquote class=\"gmail_quote\" style=\"margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex\">{inner}</blockquote></div>"
                ));
                let text = m.text.clone().unwrap_or_else(|| crate::render::plain_text_of(&crate::render::Compiler::new(&[], false).compile(&crate::html::parse(m.html.as_deref().unwrap_or("")).root)));
                let quoted: String = text.lines().map(|l| format!("> {l}\n")).collect();
                c.quote_text = Some(format!("On {when}, {} wrote:\n{quoted}", m.from.full()));
            }
            Kind::Forward => {
                c.subject = re(&m.subject, "Fwd");
                let to = m.to.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ");
                let head_text = format!(
                    "---------- Forwarded message ---------\nFrom: {}\nDate: {}\nSubject: {}\nTo: {to}\n",
                    m.from.full(),
                    long_date(m.date),
                    m.subject
                );
                let inner = match (&m.html, &m.text) {
                    (Some(h), _) => h.clone(),
                    (None, Some(t)) => crate::mime::text_to_html(t),
                    _ => String::new(),
                };
                c.quote_html = Some(format!("<div class=\"gmail_quote\"><div dir=\"ltr\" class=\"gmail_attr\">{}</div><br><br>{inner}</div>", crate::mime::text_to_html(&head_text)));
                c.quote_text = Some(format!("{head_text}\n{}", m.text.clone().unwrap_or_default()));
                c.show_quote = true;
                c.focus = 1;
            }
            Kind::New => {}
        }
        if kind != Kind::Forward {
            c.focus = 3;
        }
        c
    }

    pub fn from_draft(id: u64, info: &AccountInfo, m: &Message) -> Compose {
        let mut c = Compose::new(id, info, "");
        c.to = m.to.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ");
        c.cc = m.cc.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ");
        c.bcc = m.bcc.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ");
        c.show_cc = !c.cc.is_empty() || !c.bcc.is_empty();
        c.subject = m.subject.clone();
        // the quoted message under a reply stays as it is, outside the text box
        match &m.html {
            Some(h) => {
                let cut = h.find("<div class=\"gmail_quote").unwrap_or(h.len());
                (c.body, c.rich) = crate::rich::from_html(&h[..cut]);
                if cut < h.len() {
                    let q = h[cut..].to_string();
                    c.quote_text = Some(crate::render::plain_text_of(&crate::render::Compiler::new(&[], false).compile(&crate::html::parse(&q).root)));
                    c.quote_html = Some(q);
                }
            }
            None => c.body = m.text.clone().unwrap_or_default().replace("\r\n", "\n"),
        }
        for a in &m.attachments {
            c.files.push((a.filename.clone(), a.mime.clone(), a.data.clone().unwrap_or_default()));
            if a.data.is_none() && !a.id.is_empty() {
                c.missing.push((m.id.clone(), a.id.clone(), a.filename.clone()));
            }
        }
        c.references = m.references.clone();
        c.in_reply_to = m.references.split_whitespace().last().unwrap_or("").to_string();
        c.thread = (!m.thread_id.is_empty()).then(|| m.thread_id.clone());
        c.saved_note = "Draft".into();
        c.focus = if c.to.trim().is_empty() { 1 } else if c.subject.trim().is_empty() { 2 } else { 3 };
        c
    }

    pub fn is_blank(&self) -> bool {
        self.to.trim().is_empty() && self.subject.trim().is_empty() && self.own_text().trim().is_empty() && self.files.is_empty() && self.cc.trim().is_empty()
    }

    /// Nothing was written or attached since it opened.
    pub fn untouched(&self) -> bool {
        self.dirty_since.is_none() && self.draft_id.is_none() && !self.saving
    }

    pub fn outgoing(&self) -> crate::mime::Outgoing {
        crate::mime::Outgoing {
            from: self.from.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            subject: self.subject.clone(),
            body: self.body.clone(),
            rich: self.rich.clone(),
            quote_html: self.quote_html.clone(),
            quote_text: self.quote_text.clone(),
            in_reply_to: self.in_reply_to.clone(),
            references: self.references.clone(),
            files: self.files.clone(),
        }
    }

    pub fn title(&self) -> String {
        if !self.subject.trim().is_empty() {
            self.subject.clone()
        } else {
            match self.kind {
                Kind::New => "New Message".into(),
                Kind::Forward => "Forward".into(),
                _ => "Reply".into(),
            }
        }
    }
}

fn pct(s: &str) -> String {
    let b = s.replace('+', " ");
    let bytes = b.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

enum Out {
    Send,
    Discard,
    Close,
    Attach,
    Remove(usize),
    From(usize),
    /// put a link on these characters
    Link((usize, usize)),
}

/// People to suggest for `typed`, best first: those this account mails with, then the user's
/// other accounts and the people they mail with. Nobody who's already in `all`.
fn suggest(accts: &[Account], from: &str, typed: &str, all: &str) -> Vec<Address> {
    let q = typed.to_lowercase();
    let there = all.to_lowercase();
    let mut v: Vec<(u8, Address)> = vec![];
    let mut add = |a: &Address, far: bool| {
        let (n, e) = (a.name.to_lowercase(), a.email.to_lowercase());
        if !(n.contains(&q) || e.contains(&q)) || there.contains(&e) || v.iter().any(|x| x.1.email.eq_ignore_ascii_case(&a.email)) {
            return;
        }
        let starts = e.starts_with(&q) || n.split_whitespace().any(|w| w.starts_with(&q));
        let robot = ["noreply", "no-reply", "no_reply", "donotreply", "notification"].iter().any(|r| e.contains(r));
        v.push((u8::from(robot) * 4 + u8::from(!starts) * 2 + u8::from(far), a.clone()));
    };
    for a in accts.iter().filter(|a| a.info.email == from) {
        a.contacts.iter().for_each(|c| add(c, false));
    }
    for a in accts.iter().filter(|a| a.info.email != from) {
        add(&Address { name: a.info.name.clone(), email: a.info.email.clone() }, true);
        a.contacts.iter().for_each(|c| add(c, true));
    }
    v.sort_by_key(|x| x.0);
    v.into_iter().take(6).map(|x| x.1).collect()
}

/// The cursor or selection of a text box, as (start, end) in characters.
fn selection(ctx: &egui::Context, id: Id) -> Option<(usize, usize)> {
    let r = egui::TextEdit::load_state(ctx, id)?.cursor.char_range()?;
    let [a, b] = r.sorted_cursors();
    Some((a.index.0, b.index.0))
}

fn select(ctx: &egui::Context, id: Id, (a, b): (usize, usize)) {
    use egui::text::{CCursor, CCursorRange};
    let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(b), secondary: CCursor::new(a), h_pos: None }));
    st.store(ctx, id);
}

impl App {
    /// Sends one compose window, after asking about anything that looks forgotten.
    fn try_send(&mut self, id: u64) {
        let Some(c) = self.composes.iter().find(|c| c.id == id) else { return };
        let all = format!("{},{},{}", c.to, c.cc, c.bcc);
        let addrs = crate::mime::parse_addresses(&all);
        if addrs.is_empty() {
            self.toast("Please specify at least one recipient.", None);
            return;
        }
        if let Some(bad) = addrs.iter().find(|a| !a.email.contains('@') || a.email.contains(' ')) {
            self.toast(format!("The address \"{}\" isn't recognized. Please check it.", bad.email), None);
            return;
        }
        let own = c.own_text();
        let ask = if c.files.is_empty() && mentions_attachment(own) {
            Some("You wrote about an attachment, but no file is attached. Send anyway?")
        } else if c.subject.trim().is_empty() && own.trim().is_empty() {
            Some("Send this message without a subject or text in the body?")
        } else if c.subject.trim().is_empty() {
            Some("Send this message without a subject?")
        } else {
            None
        };
        match ask {
            Some(text) => self.popup = Some(Popup::Confirm { text: text.into(), ok: "Send anyway".into(), act: Act::SendNow(id) }),
            None => self.acts.push(Act::SendNow(id)),
        }
    }

    /// The message files dropped or pasted into the window go to: the one being typed in, else
    /// the newest open one, else a new one.
    fn file_target(&mut self) -> Option<u64> {
        let focus = self.ctx.memory(|m| m.focused());
        let open = |c: &&Compose| !c.closing && !c.minimized;
        if let Some(c) = self.composes.iter().find(|c| focus.is_some() && c.body_id == focus).or(self.composes.iter().filter(open).next_back()) {
            return Some(c.id);
        }
        self.acct()?;
        let n = self.composes.len();
        self.new_message();
        self.composes.get(n).map(|c| c.id)
    }

    /// Files dragged onto the window, and pictures pasted from the clipboard.
    pub fn dropped_and_pasted(&mut self) {
        let (files, images) = self.ctx.input(|i| {
            let f: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            let p: Vec<_> = i.events.iter().filter_map(|e| if let egui::Event::PasteImage(p) = e { Some(p.clone()) } else { None }).collect();
            (f, p)
        });
        if !files.is_empty() {
            if let Some(id) = self.file_target() {
                self.attach(id, files);
            }
        }
        // a picture needs an open message; pasting in the list shouldn't start one
        if !images.is_empty() && self.composes.iter().any(|c| !c.closing && !c.minimized) {
            let Some(id) = self.file_target() else { return };
            for (k, p) in images.into_iter().enumerate() {
                let rgba: Vec<u8> = p.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                let mut png = std::io::Cursor::new(vec![]);
                let Some(img) = image::RgbaImage::from_raw(p.size()[0] as u32, p.size()[1] as u32, rgba) else { continue };
                if img.write_to(&mut png, image::ImageFormat::Png).is_ok() {
                    let n = if k > 0 { format!(" ({k})") } else { String::new() };
                    self.add_file(id, format!("Image {}{n}.png", chrono::Local::now().format("%Y-%m-%d %H%M%S")), png.into_inner());
                }
            }
        }
        // where the files will land
        if self.ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let pal = self.pal;
            let r = self.ctx.content_rect();
            let p = self.ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("drop_hint")));
            p.rect_filled(r, 0.0, Color32::from_black_alpha(120));
            let b = egui::Rect::from_center_size(r.center(), vec2(360.0, 120.0));
            p.rect_filled(b, CornerRadius::same(16), pal.panel);
            p.rect_stroke(b.shrink(6.0), CornerRadius::same(12), Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside);
            crate::bidi::text(&p, b.center() - vec2(0.0, 16.0), Align2::CENTER_CENTER, icon::ATTACH, icon_font(26.0), pal.accent);
            let hint = if self.composes.iter().any(|c| !c.closing && !c.minimized) { "Drop files to attach them" } else { "Drop files to send them in a new message" };
            crate::bidi::text(&p, b.center() + vec2(0.0, 20.0), Align2::CENTER_CENTER, hint, bold(14.0), pal.text);
        }
    }

    fn attach(&mut self, id: u64, paths: Vec<PathBuf>) {
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if path.is_dir() {
                self.toast(format!("\"{name}\" is a folder. Zip it first, then attach the zip."), None);
                continue;
            }
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILES as u64) {
                self.toast(format!("{name} is larger than 25 MB, the most Gmail can send."), None);
                continue;
            }
            match std::fs::read(&path) {
                Ok(data) => self.add_file(id, name, data),
                Err(e) => {
                    self.toast(format!("Couldn't read {name}: {e}"), None);
                }
            }
        }
    }

    fn add_file(&mut self, id: u64, name: String, data: Vec<u8>) {
        let t = now(&self.ctx);
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        if c.files.iter().map(|f| f.2.len()).sum::<usize>() + data.len() > MAX_FILES {
            self.toast(format!("{name} wasn't attached: together the files would be over 25 MB, the most Gmail can send."), None);
            return;
        }
        let mime = crate::mime::mime_for(&name).to_string();
        c.files.push((name, mime, data));
        c.touch(t);
    }

    /// Starts downloading the attachments a message still lacks, so they're there in time.
    pub fn fetch_missing(&mut self, id: u64) {
        let Some(c) = self.composes.iter().find(|c| c.id == id) else { return };
        let Some(api) = self.accts.iter().find(|a| a.info.email == c.from.email).and_then(|a| a.api.clone()) else { return };
        for (msg, att, name) in c.missing.clone() {
            let api = api.clone();
            self.hub.run(move || {
                let res = api.attachment(&msg, &att);
                Ev::Attached { compose: id, att, name, res }
            });
        }
    }

    /// To, Cc or Bcc, with its suggestions. Returns (changed, Tab or Enter was pressed).
    fn addr_field(ui: &mut egui::Ui, pal: &crate::theme::Pal, accts: &[Account], c: &mut Compose, which: u8, focus: bool) -> (bool, bool) {
        let label = ["", "To", "Cc", "Bcc"][which as usize];
        let from = c.from.email.clone();
        let mut changed = false;
        // ↑ and ↓ move through the suggestions; they'd move the text cursor otherwise
        let (mut up, mut down) = (false, false);
        if c.sugg.is_some_and(|s| s.0 == which) {
            ui.input_mut(|i| {
                down = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                up = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            });
        }
        let id = c.id;
        let resp = ui
            .horizontal(|ui| {
                ui.label(RichText::new(label).color(pal.faint));
                let extra = which == 1 && !c.show_cc;
                let w = ui.available_width() - if extra { 64.0 } else { 0.0 };
                let text = match which {
                    1 => &mut c.to,
                    2 => &mut c.cc,
                    _ => &mut c.bcc,
                };
                let r = crate::bidi::text_edit(ui, text, font(14.0), false, &format!("{label}{id}"), |t| t.frame(egui::Frame::NONE).desired_width(w).margin(Margin::symmetric(0, 6)));
                if focus {
                    r.request_focus();
                }
                if extra && ui.add(egui::Button::new(RichText::new("Cc Bcc").color(pal.dim).size(13.0)).frame(false)).clicked() {
                    c.show_cc = true;
                }
                r
            })
            .inner;
        crate::widgets::hline(ui, pal.line);
        changed |= resp.changed();
        let text = match which {
            1 => &mut c.to,
            2 => &mut c.cc,
            _ => &mut c.bcc,
        };
        let done = (resp.has_focus() || resp.lost_focus()) && ui.input(|i| (i.key_pressed(egui::Key::Tab) || i.key_pressed(egui::Key::Enter)) && !i.modifiers.shift && !i.modifiers.ctrl);
        let last = text.rsplit([',', ';']).next().unwrap_or("").trim().to_string();
        let complete = last.split_once('@').is_some_and(|(u, d)| !u.is_empty() && d.contains('.'));
        let rest = text.rfind([',', ';']).map_or("", |p| &text[..p]);
        let hits = if last.is_empty() || !(resp.has_focus() || resp.lost_focus()) { vec![] } else { suggest(accts, &from, &last, rest) };
        let sel = match c.sugg {
            Some((f, s)) if f == which && !resp.changed() => (s + usize::from(down)).saturating_sub(usize::from(up)).min(hits.len().saturating_sub(1)),
            _ => 0,
        };
        let moved = c.sugg.is_some_and(|s| s.0 == which && s.1 > 0);
        let put = |text: &mut String, full: String| {
            let keep = text.rfind([',', ';']).map_or("", |p| text[..p].trim());
            *text = if keep.is_empty() { format!("{full}, ") } else { format!("{keep}, {full}, ") };
        };
        let mut pick = None;
        if done {
            // finish the address: the highlighted person if what's typed is only part of one
            c.sugg = None;
            if !last.is_empty() {
                match hits.get(sel).filter(|_| !complete || moved) {
                    Some(h) => put(text, h.full()),
                    None => put(text, last.clone()),
                }
                changed = true;
            }
        } else if resp.has_focus() && !hits.is_empty() {
            c.sugg = Some((which, sel));
            egui::Area::new(Id::new(("sugg", id, which))).fixed_pos(resp.rect.left_bottom()).order(egui::Order::Tooltip).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).corner_radius(8.0).inner_margin(Margin::symmetric(0, 6)).show(ui, |ui| {
                    ui.set_width(380.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (k, a) in hits.iter().enumerate() {
                        let (r, row) = ui.allocate_exact_size(vec2(380.0, 44.0), Sense::click());
                        if k == sel || row.hovered() {
                            ui.painter().rect_filled(r, 0.0, pal.hover);
                        }
                        if k == sel {
                            ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, pal.accent);
                        }
                        let name = if a.name.is_empty() { a.email.split('@').next().unwrap_or("").to_string() } else { a.name.clone() };
                        let g = crate::bidi::truncated(ui.painter(), name, bold(13.0), pal.text, 350.0);
                        ui.painter().galley(r.min + vec2(16.0, 4.0), g, pal.text);
                        let g = crate::bidi::truncated(ui.painter(), &a.email, font(12.0), pal.dim, 350.0);
                        ui.painter().galley(r.min + vec2(16.0, 23.0), g, pal.dim);
                        // pressed, not clicked: the press takes the focus, which closes the list
                        if row.is_pointer_button_down_on() || row.clicked() {
                            pick = Some(a.full());
                        }
                    }
                });
            });
        } else if c.sugg.is_some_and(|s| s.0 == which) {
            c.sugg = None;
        }
        if let Some(full) = pick {
            put(text, full);
            c.sugg = None;
            changed = true;
            // go on typing after it
            let n = text.chars().count();
            select(ui.ctx(), resp.id, (n, n));
            resp.request_focus();
            ui.ctx().request_repaint();
        }
        (changed, done)
    }

    /// The fields of a message being written (shared by windows and inline replies).
    fn compose_fields(&mut self, ui: &mut egui::Ui, idx: usize, out: &mut Option<Out>, height: f32) {
        let pal = self.pal;
        let t = now(&self.ctx);
        let popup = self.popup.is_some();
        let spell_on = self.s.spellcheck;
        let alone = self.composes.iter().filter(|x| !x.closing && !x.minimized).count() == 1;
        let accts = &self.accts;
        let c = &mut self.composes[idx];
        let mut changed = false;
        if accts.len() > 1 && !c.inline {
            ui.horizontal(|ui| {
                ui.label(RichText::new("From").color(pal.faint));
                egui::ComboBox::from_id_salt(("from", c.id)).height(420.0).selected_text(&c.from.email).show_ui(ui, |ui| {
                    for (i, a) in accts.iter().enumerate() {
                        if ui.selectable_label(a.info.email == c.from.email, &a.info.email).clicked() {
                            *out = Some(Out::From(i));
                        }
                    }
                });
            });
            crate::widgets::hline(ui, pal.line);
        }
        let focus = std::mem::take(&mut c.focus);
        // Tab/Enter in an address box goes on to the next box, like Gmail (egui alone would move
        // to the "Cc Bcc" button)
        let (ch, done) = Self::addr_field(ui, &pal, accts, c, 1, focus == 1);
        changed |= ch;
        let subject = !c.inline || c.kind == Kind::Forward;
        let after = if subject { 2 } else { 3 };
        if done {
            c.focus = if c.show_cc { 4 } else { after };
            ui.ctx().request_repaint();
        }
        if c.show_cc {
            for (which, f, next) in [(2, 4, 5), (3, 5, after)] {
                let (ch, done) = Self::addr_field(ui, &pal, accts, c, which, focus == f);
                changed |= ch;
                if done {
                    c.focus = next;
                    ui.ctx().request_repaint();
                }
            }
        }
        if subject {
            let w = ui.available_width();
            let r = crate::bidi::text_edit(ui, &mut c.subject, font(14.0), false, &format!("subj{}", c.id), |t| t.frame(egui::Frame::NONE).desired_width(w).hint_text("Subject").margin(Margin::symmetric(0, 6)));
            if focus == 2 {
                r.request_focus();
            }
            changed |= r.changed();
            crate::widgets::hline(ui, pal.line);
        }
        ui.add_space(4.0);
        let ctx = ui.ctx().clone();
        // styles from the keyboard, before the text box sees the keys (it has its own Ctrl+K and U)
        let mut style = 0;
        let mut list = None;
        let mut link = false;
        let mut plain = false;
        if c.body_id.is_some_and(|id| ctx.memory(|m| m.has_focus(id))) {
            use egui::{Key, Modifiers};
            let shift = Modifiers::CTRL | Modifiers::SHIFT;
            ui.input_mut(|i| {
                // the ones with Shift first: Ctrl+X also matches Ctrl+Shift+X
                if i.consume_key(shift, Key::X) {
                    style = STRIKE;
                }
                if i.consume_key(shift, Key::Num7) {
                    list = Some(true);
                }
                if i.consume_key(shift, Key::Num8) {
                    list = Some(false);
                }
                for (k, s) in [(Key::B, BOLD), (Key::I, ITALIC), (Key::U, UNDERLINE)] {
                    if i.consume_key(Modifiers::CTRL, k) {
                        style = s;
                    }
                }
                link = i.consume_key(Modifiers::CTRL, Key::K);
                plain = i.consume_key(Modifiers::CTRL, Key::Backslash);
            });
        }
        let before = c.body.clone();
        let r = egui::ScrollArea::vertical()
            .id_salt(("body", c.id))
            .max_height(height)
            .min_scrolled_height(height.min(120.0))
            .show(ui, |ui| {
                let w = ui.available_width();
                let rich = &c.rich;
                let sig_tail = if c.sig.is_empty() { String::new() } else { format!("-- \n{}", c.sig) };
                let cursor = c.last_cursor;
                let styles = |text: &str| -> Vec<egui::TextFormat> {
                    let mut v: Vec<egui::TextFormat> = if rich.is_plain() && rich.typing.is_none() {
                        vec![]
                    } else {
                        rich.mapped(&before, text, None)
                            .iter()
                            .map(|a| {
                                let linked = a >> 5 != 0;
                                let color = if linked { pal.link } else { pal.text };
                                let line = |on: bool| if on { Stroke::new(1.0, color) } else { Stroke::NONE };
                                egui::TextFormat {
                                    font_id: if a & BOLD != 0 { bold(14.0) } else { font(14.0) },
                                    color,
                                    italics: a & ITALIC != 0,
                                    underline: line(linked || a & UNDERLINE != 0),
                                    strikethrough: line(a & STRIKE != 0),
                                    ..Default::default()
                                }
                            })
                            .collect()
                    };
                    // misspelled words get a red line (not the signature, not the word being typed)
                    if spell_on {
                        let n = text.chars().count();
                        let limit = if sig_tail.is_empty() { n } else { text.strip_suffix(sig_tail.as_str()).map_or(n, |s| s.chars().count()) };
                        let bad = crate::spell::misspelled(text, limit, Some(cursor));
                        if !bad.is_empty() {
                            if v.len() != n {
                                v = vec![egui::TextFormat { font_id: font(14.0), color: pal.text, ..Default::default() }; n];
                            }
                            for (a, b) in bad {
                                for f in &mut v[a.min(n)..b.min(n)] {
                                    f.underline = Stroke::new(1.5, pal.red);
                                }
                            }
                        }
                    }
                    v
                };
                let rows = if c.inline { 5 } else { 12 };
                let r = crate::bidi::rich_edit(ui, &mut c.body, font(14.0), true, &format!("body{}", c.id), &styles, |t| t.frame(egui::Frame::NONE).desired_width(w).desired_rows(rows).lock_focus(true));
                if c.quote_html.is_some() && c.kind != Kind::Forward {
                    let b = egui::Button::new(RichText::new("•••").size(11.0).color(pal.dim)).corner_radius(4.0).fill(pal.chip).min_size(vec2(26.0, 12.0));
                    if ui.add(b).tip(if c.show_quote { "Hide expanded content" } else { "Show trimmed content" }).clicked() {
                        c.show_quote = !c.show_quote;
                    }
                }
                if c.show_quote {
                    if let Some(q) = &c.quote_text {
                        ui.label(crate::bidi::wt(ui, RichText::new(q).color(pal.dim).size(13.0)));
                    }
                }
                r
            })
            .inner;
        c.body_id = Some(r.id);
        if focus == 3 {
            r.request_focus();
            // put the cursor at the start (above the signature)
            select(&ctx, r.id, (0, 0));
        }
        let mut sel = selection(&ctx, r.id).unwrap_or_else(|| {
            let n = c.own_text().trim_end().chars().count();
            (n, n)
        });
        if c.body != before {
            changed = true;
            if let Some(k) = c.rich.edited(&before, &mut c.body, Some(sel.1)) {
                sel = (k, k);
                select(&ctx, r.id, sel);
            }
            ctx.request_repaint();
        } else if sel.1 != c.last_cursor {
            // moved somewhere else: what's typed there looks like the text around it
            c.rich.typing = None;
        }
        c.last_cursor = sel.1;
        // right click: spelling suggestions for the word there, then cut / copy / paste
        let mut edit: Option<((usize, usize), String)> = None;
        let mut select_all = false;
        r.context_menu(|ui| {
            ui.set_min_width(200.0);
            if spell_on {
                if let Some((a, b, word)) = crate::spell::wrong_word_at(&c.body, sel.1) {
                    let sugg = crate::spell::suggestions(&word);
                    if sugg.is_empty() {
                        ui.label(RichText::new("No spelling suggestions").color(pal.faint));
                    }
                    for s in sugg {
                        if ui.button(crate::bidi::wt(ui, RichText::new(&s).font(bold(14.0)))).clicked() {
                            edit = Some(((a, b), s));
                        }
                    }
                    ui.separator();
                    if ui.button("Add to dictionary").clicked() {
                        crate::spell::add(&word);
                        ui.close();
                    }
                    if ui.button("Ignore").clicked() {
                        crate::spell::ignore(&word);
                        ui.close();
                    }
                    ui.separator();
                }
            }
            let picked: String = c.body.chars().skip(sel.0).take(sel.1 - sel.0).collect();
            let some = !picked.is_empty();
            if ui.add_enabled(some, egui::Button::new("Cut").shortcut_text("Ctrl+X")).clicked() {
                ui.ctx().copy_text(picked.clone());
                edit = Some((sel, String::new()));
            }
            if ui.add_enabled(some, egui::Button::new("Copy").shortcut_text("Ctrl+C")).clicked() {
                ui.ctx().copy_text(picked);
                ui.close();
            }
            if ui.add(egui::Button::new("Paste").shortcut_text("Ctrl+V")).clicked() {
                if let Some(t) = arboard::Clipboard::new().ok().and_then(|mut cb| cb.get_text().ok()) {
                    edit = Some((sel, t.replace("\r\n", "\n")));
                }
                ui.close();
            }
            if ui.add(egui::Button::new("Select all").shortcut_text("Ctrl+A")).clicked() {
                select_all = true;
                ui.close();
            }
        });
        if let Some(((a, b), with)) = edit {
            let old = c.body.clone();
            let byte = |k: usize| c.body.char_indices().nth(k).map_or(c.body.len(), |(i, _)| i);
            let (ba, bb) = (byte(a), byte(b));
            c.body.replace_range(ba..bb, &with);
            let mut cur = a + with.chars().count();
            if let Some(k) = c.rich.edited(&old, &mut c.body, Some(cur)) {
                cur = k;
            }
            sel = (cur, cur);
            select(&ctx, r.id, sel);
            c.last_cursor = cur;
            ctx.memory_mut(|m| m.request_focus(r.id));
            changed = true;
            ctx.request_repaint();
        }
        if select_all {
            sel = (0, c.body.chars().count());
            select(&ctx, r.id, sel);
            ctx.memory_mut(|m| m.request_focus(r.id));
        }
        if !c.files.is_empty() {
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt(("files", c.id)).max_height(116.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, (name, _, data)) in c.files.iter().enumerate() {
                    let waiting = data.is_empty() && c.missing.iter().any(|m| m.2 == *name);
                    Frame::new().fill(pal.chip).corner_radius(4.0).inner_margin(Margin::symmetric(8, 1)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let g = crate::bidi::truncated(ui.painter(), name, bold(14.0), pal.link, (ui.available_width() - 170.0).max(60.0));
                            let (nr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(nr.min, g, pal.link);
                            ui.label(RichText::new(if waiting { "downloading…".to_string() } else { format!("({})", crate::model::human_size(data.len() as u64)) }).color(pal.faint));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(egui::Button::new(RichText::new(icon::CLOSE).font(icon_font(10.0)).color(pal.dim)).frame(false)).tip("Remove this attachment").clicked() {
                                    *out = Some(Out::Remove(i));
                                }
                            });
                        });
                    });
                }
            });
        }
        ui.add_space(4.0);
        // formatting: B I U S, lists, link, clear
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let on = c.rich.active(sel);
            let btn = |ui: &mut egui::Ui, glyph: &str, tip: &str, on: bool| {
                let (r, b) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::click());
                if on || b.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(6), if on { pal.nav_on } else { pal.hover });
                }
                crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, glyph, icon_font(14.0), if on { pal.nav_on_text } else { pal.dim });
                b.tip(tip).clicked()
            };
            for (g, tip, s) in [("\u{E8DD}", "Bold (Ctrl+B)", BOLD), ("\u{E8DB}", "Italic (Ctrl+I)", ITALIC), ("\u{E8DC}", "Underline (Ctrl+U)", UNDERLINE), ("\u{EDE0}", "Strikethrough (Ctrl+Shift+X)", STRIKE)] {
                if btn(ui, g, tip, on & s != 0) {
                    style = s;
                }
            }
            ui.add_space(8.0);
            if btn(ui, "\u{E8FD}", "Bulleted list (Ctrl+Shift+8)", false) {
                list = Some(false);
            }
            // no icon for this one in Windows' font: drawn as 1, 2, 3 with lines
            let (r, b) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::click());
            if b.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(6), pal.hover);
            }
            for k in 0..3 {
                let y = r.center().y + (k as f32 - 1.0) * 5.0;
                crate::bidi::text(ui.painter(), egui::pos2(r.center().x - 5.0, y), Align2::CENTER_CENTER, (k + 1).to_string(), font(6.5), pal.dim);
                ui.painter().hline(r.center().x - 1.0..=r.center().x + 7.0, y, Stroke::new(1.0, pal.dim));
            }
            if b.tip("Numbered list (Ctrl+Shift+7)").clicked() {
                list = Some(true);
            }
            ui.add_space(8.0);
            link |= btn(ui, icon::LINK, "Insert link (Ctrl+K)", c.rich.link_span(sel.0).is_some());
            plain |= btn(ui, "\u{E75C}", "Remove formatting (Ctrl+\\)", false);
        });
        if style != 0 || list.is_some() || plain {
            c.rich.at.resize(c.body.chars().count(), 0);
            if style != 0 {
                c.rich.toggle(style, sel);
            }
            if plain {
                c.rich.clear(sel);
            }
            if let Some(numbered) = list {
                sel = c.rich.toggle_list(&mut c.body, sel, numbered);
            }
            // back to the text, with the same selection
            select(&ctx, r.id, sel);
            c.last_cursor = sel.1;
            ctx.memory_mut(|m| m.request_focus(r.id));
            changed = true;
            ctx.request_repaint();
        }
        if link {
            *out = Some(Out::Link(sel));
        }
        if changed {
            c.touch(t);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let send = pill(ui, "Send", None, pal.accent, pal.accent_text);
            // Ctrl+Enter sends the message the cursor is in, not every open one
            let mine = ui.memory(|m| m.focused().is_some_and(|f| alone || Some(f) == c.body_id));
            let keyed = mine && !popup && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
            if send.tip("Send (Ctrl+Enter)").clicked() || keyed {
                *out = Some(Out::Send);
            }
            if icon_btn(ui, icon::ATTACH, "Attach files (or drag them here)", 18.0, pal.dim).clicked() {
                *out = Some(Out::Attach);
            }
            let w = (ui.available_width() - 48.0).max(10.0);
            let g = crate::bidi::truncated(ui.painter(), &c.saved_note, font(12.0), pal.faint, w);
            let (nr, nresp) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(nr.min, g, pal.faint);
            if !c.saved_note.is_empty() {
                nresp.tip(&c.saved_note);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, icon::DELETE, "Discard draft", 18.0, pal.dim).clicked() {
                    *out = Some(Out::Discard);
                }
            });
        });
    }

    /// Puts the link from the "Link" dialog into the text.
    pub fn set_link(&mut self, id: u64, sel: (usize, usize), label: &str, url: &str) {
        let t = now(&self.ctx);
        let ctx = self.ctx.clone();
        let Some(c) = self.composes.iter_mut().find(|c| c.id == id) else { return };
        let url = url.trim();
        let full = if url.is_empty() || url.contains("://") || url.starts_with("mailto:") {
            url.to_string()
        } else if url.contains('@') && !url.contains('/') {
            format!("mailto:{url}")
        } else {
            format!("https://{url}")
        };
        let label = if label.trim().is_empty() { url } else { label };
        let end = c.rich.set_link(&mut c.body, sel, label, &full);
        c.touch(t);
        if let Some(b) = c.body_id {
            select(&ctx, b, (end, end));
            c.last_cursor = end;
            ctx.memory_mut(|m| m.request_focus(b));
        }
    }

    fn compose_out(&mut self, id: u64, out: Out) {
        match out {
            Out::Send => self.try_send(id),
            Out::Discard => self.discard(id),
            Out::Close => {
                // closing keeps it as a draft (already saved or saved now)
                if let Some(p) = self.composes.iter().position(|c| c.id == id) {
                    let c = &mut self.composes[p];
                    if c.is_blank() && c.draft_id.is_none() && !c.saving {
                        keep::remove(&c.key);
                        self.composes.remove(p);
                    } else if c.dirty_since.is_some() || c.saving || c.draft_id.is_none() {
                        // saved by autosave next frame, then removed
                        if c.dirty_since.is_some() || c.draft_id.is_none() && !c.saving {
                            c.dirty_since = Some(-100.0);
                        }
                        c.closing = true;
                    } else {
                        self.composes.remove(p);
                        self.toast("Draft saved.", None);
                    }
                }
            }
            Out::Attach => {
                let files = crate::sys::pick_files();
                self.attach(id, files);
            }
            Out::Remove(i) => {
                let t = now(&self.ctx);
                if let Some(c) = self.composes.iter_mut().find(|c| c.id == id) {
                    if i < c.files.len() {
                        let (name, _, data) = c.files.remove(i);
                        if let Some(p) = c.missing.iter().position(|m| m.2 == name).filter(|_| data.is_empty()) {
                            c.missing.remove(p);
                        }
                        c.touch(t);
                    }
                }
            }
            Out::Link(sel) => {
                let Some(c) = self.composes.iter().find(|c| c.id == id) else { return };
                // on an existing link: change that one
                let (sel, url) = match c.rich.link_span(sel.0) {
                    Some((a, b, u)) if sel.1 <= b => ((a, b), u),
                    _ => (sel, String::new()),
                };
                let text: String = c.body.chars().skip(sel.0).take(sel.1 - sel.0).collect();
                let url = if url.is_empty() && (text.starts_with("http") || text.starts_with("www.")) { text.clone() } else { url };
                self.popup = Some(Popup::Link { compose: id, sel, text, url, first: true });
            }
            Out::From(i) => {
                let t = now(&self.ctx);
                let Some(info) = self.accts.get(i).map(|a| a.info.clone()) else { return };
                let sig = self.s.signature.get(&info.email).cloned().unwrap_or_default();
                let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
                let c = &mut self.composes[p];
                if c.from.email == info.email {
                    return;
                }
                if !c.missing.is_empty() || c.saving {
                    self.toast("One moment, this message is still loading or saving. Try again.", None);
                    return;
                }
                let old = (c.from.email.clone(), c.draft_id.take());
                c.from = Address { name: info.name, email: info.email };
                // conversations are separate in every account
                c.thread = None;
                // the new account's signature instead of the old one's
                let own = c.own_text().to_string();
                if own.len() < c.body.len() || c.sig.is_empty() && !sig.is_empty() {
                    let own = if c.sig.is_empty() { format!("{own}\n\n") } else { own };
                    let new = if sig.is_empty() { own.trim_end().to_string() } else { format!("{own}-- \n{sig}") };
                    c.rich.at = c.rich.mapped(&c.body, &new, None);
                    c.body = new;
                    c.sig = sig;
                }
                c.touch(t);
                if let (email, Some(d)) = old {
                    if let Some(api) = self.accts.iter().find(|a| a.info.email == email).and_then(|a| a.api.clone()) {
                        self.hub.must(move || {
                            let _ = api.delete_draft(&d);
                            Ev::Nothing
                        });
                    }
                }
            }
        }
    }

    /// Finishes closing windows whose draft was saved.
    fn reap_closed(&mut self) {
        let done: Vec<u64> = self.composes.iter().filter(|c| c.closing && !c.saving && c.dirty_since.is_none()).map(|c| c.id).collect();
        for id in done {
            self.composes.retain(|c| c.id != id);
            self.toast("Draft saved.", None);
        }
    }

    /// The inline reply in the open conversation, if any.
    pub fn inline_compose_ui(&mut self, ui: &mut egui::Ui) {
        let Some(idx) = self.composes.iter().position(|c| c.inline && !c.closing) else { return };
        let pal = self.pal;
        let id = self.composes[idx].id;
        let mut out = None;
        ui.add_space(8.0);
        let shown = ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            let info = self.acct().map(|a| a.info.clone()).unwrap_or_default();
            crate::widgets::avatar(ui, &mut self.images, r, &info.name, &info.email, &info.picture);
            ui.add_space(8.0);
            let w = ui.available_width() - 16.0;
            Frame::new().fill(pal.panel).corner_radius(8.0).stroke(Stroke::new(1.0, pal.line)).shadow(egui::epaint::Shadow { offset: [0, 1], blur: 6, spread: 0, color: Color32::from_black_alpha(40) }).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| ui.vertical(|ui| {
                ui.set_width(w - 28.0);
                ui.horizontal(|ui| {
                    let k = self.composes[idx].kind;
                    let ic = match k {
                        Kind::Forward => icon::FORWARD,
                        Kind::ReplyAll => icon::REPLY_ALL,
                        _ => icon::REPLY,
                    };
                    ui.label(crate::bidi::wt(ui, RichText::new(ic).font(icon_font(14.0)).color(pal.dim)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_btn(ui, icon::OPEN, "Pop out reply", 14.0, pal.dim).clicked() {
                            self.composes[idx].inline = false;
                        }
                    });
                });
                self.compose_fields(ui, idx, &mut out, 320.0);
            }));
        });
        // a new reply opens under the messages: bring it into view
        if self.composes[idx].reveal > 0 {
            self.composes[idx].reveal -= 1;
            ui.scroll_to_rect(shown.response.rect.expand(16.0), Some(Align::BOTTOM));
            ui.ctx().request_repaint();
        }
        if let Some(o) = out {
            self.compose_out(id, o);
        }
    }

    /// The floating windows, docked at the bottom right like Gmail's.
    pub fn compose_windows(&mut self, ctx: &egui::Context) {
        self.reap_closed();
        // a reply belongs to its own conversation: in any other view it becomes a window
        let open = self.open.clone();
        self.composes.retain(|c| !(c.inline && c.untouched() && c.thread != open));
        for c in self.composes.iter_mut().filter(|c| c.inline) {
            if self.open.is_none() || c.thread != self.open {
                c.inline = false;
            }
        }
        let pal = self.pal;
        let screen = ctx.content_rect();
        let mut right = screen.right() - 16.0;
        let ids: Vec<u64> = self.composes.iter().filter(|c| !c.inline && !c.closing).map(|c| c.id).rev().collect();
        for id in ids {
            let Some(idx) = self.composes.iter().position(|c| c.id == id) else { continue };
            let (min, max) = (self.composes[idx].minimized, self.composes[idx].maximized);
            let w = if max { (screen.width() * 0.7).min(1000.0) } else { 540.0f32.min(screen.width() - 32.0) };
            let h = if min { 40.0 } else if max { screen.height() * 0.85 } else { 560.0f32.min(screen.height() - 90.0) };
            let pos = if max { egui::pos2(screen.center().x - w / 2.0, screen.center().y - h / 2.0) } else { egui::pos2(right - w, screen.bottom() - h) };
            if !max {
                right -= w + 16.0;
            }
            let mut out = None;
            let mut toggle_min = false;
            let mut toggle_max = false;
            egui::Area::new(Id::new(("compose", id))).fixed_pos(pos).order(egui::Order::Foreground).show(ctx, |ui| {
                Frame::new()
                    .fill(pal.panel)
                    .corner_radius(CornerRadius { nw: 12, ne: 12, sw: if max { 12 } else { 0 }, se: if max { 12 } else { 0 } })
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if pal.dark { 160 } else { 70 }) })
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.set_height(h);
                        // title bar
                        let (bar, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                        ui.painter().rect_filled(bar, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, if pal.dark { pal.compose } else { pal.row_read });
                        {
                            // single line, cut with … before the window buttons
                            let mut job = egui::text::LayoutJob::simple_singleline(self.composes[idx].title(), bold(14.0), pal.text);
                            job.wrap = egui::text::TextWrapping::truncate_at_width((w - 16.0 - 104.0).max(40.0));
                            let g = crate::bidi::layout(ui.painter(), job);
                            ui.painter().galley(egui::pos2(bar.left() + 16.0, bar.center().y - g.size().y / 2.0), g, pal.text);
                        }
                        if resp.clicked() {
                            toggle_min = true;
                        }
                        let mut x = bar.right() - 20.0;
                        for (ic, tip, which) in [(icon::CLOSE, "Save & close", 0), (if max { icon::SHRINK } else { icon::EXPAND }, if max { "Exit full screen" } else { "Full screen" }, 1), (icon::MINIMIZE, "Minimize", 2)] {
                            let r = egui::Rect::from_center_size(egui::pos2(x, bar.center().y), vec2(28.0, 28.0));
                            let b = ui.interact(r, Id::new(("cbtn", id, which)), Sense::click()).tip(tip);
                            if b.hovered() {
                                ui.painter().circle_filled(r.center(), 14.0, pal.hover);
                            }
                            crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, ic, icon_font(12.0), pal.dim);
                            if b.clicked() {
                                match which {
                                    0 => out = Some(Out::Close),
                                    1 => toggle_max = true,
                                    _ => toggle_min = true,
                                }
                            }
                            x -= 30.0;
                        }
                        if !min {
                            Frame::new().inner_margin(Margin { left: 16, right: 16, top: 2, bottom: 12 }).show(ui, |ui| {
                                ui.set_width(w - 32.0);
                                let c = &self.composes[idx];
                                let rows = if self.accts.len() > 1 { 3.0 } else { 2.0 } + if c.show_cc { 2.0 } else { 0.0 };
                                let files = (c.files.len() as f32 * 40.0).min(120.0);
                                let body_h = (h - 40.0 - 120.0 - rows * 45.0 - files).max(80.0);
                                self.compose_fields(ui, idx, &mut out, body_h);
                            });
                        }
                    });
            });
            if toggle_min {
                self.composes[idx].minimized = !min;
                self.composes[idx].maximized = false;
            }
            if toggle_max {
                self.composes[idx].maximized = !max;
                self.composes[idx].minimized = false;
            }
            if let Some(o) = out {
                self.compose_out(id, o);
            }
        }
    }
}


#[cfg(test)]
mod live {
    use super::*;
    /// Sends a real message to yourself through the same code the app uses, then replies to it.
    /// `GM_SEND_TEST=<one of your signed-in addresses> build.ps1 test -- --ignored send_test`
    #[test]
    #[ignore]
    fn send_test() {
        let Ok(email) = std::env::var("GM_SEND_TEST") else { return };
        let s = crate::config::Settings::load();
        let info = s.accounts.iter().find(|a| a.email.eq_ignore_ascii_case(&email)).expect("account").clone();
        let sig = s.signature.get(&info.email).cloned().unwrap_or_default();
        let api = crate::api::Api::new(crate::config::load_client().expect("client"), crate::auth::stored_refresh_token(&info.email).expect("token"));
        let mut c = Compose::new(1, &info, &sig);
        c.to = info.email.clone();
        c.subject = "gmail-rs formatting test".into();
        c.body = format!(
            "Hi! This was written in gmail-rs. Compare it with how Gmail shows it.\n\n\
             Two  spaces, three   spaces, and a tab:\there.\n    This line starts with 4 spaces.\n        This one with 8.\n\n\
             A list:\n- first\n- second\n  - indented\n\n\
             שלום, זו שורה בעברית עם English באמצע.\n\
             שורה שנייה בעברית, 123 מספרים.\n\n\
             Links: https://github.com/Daniel-Geron/gmail-rs, www.google.com and {}.\n\
             Not a tag: <b>this should not be bold</b> & 5 < 6 > 4.\n\n\n\
             (two blank lines above)\nThe end.{}",
            info.email, c.body
        );
        let raw = crate::mime::build(&c.outgoing());
        let id = api.send(&raw, None).expect("send");
        eprintln!("sent {id}");
        std::thread::sleep(std::time::Duration::from_secs(4));
        let msg = api.message_meta(&id).expect("meta");
        let thread_id = msg["threadId"].as_str().unwrap().to_string();
        let t = api.thread(&thread_id).expect("thread");
        let m = t.messages.last().unwrap();
        let mut r = Compose::reply(2, &info, m, Kind::Reply, &sig);
        r.body = format!("And this is a reply from gmail-rs.\nIt should show the original as a quote, collapsed behind \"•••\" like Gmail.\n\nתשובה בעברית.{}", r.body);
        let raw = crate::mime::build(&r.outgoing());
        let id2 = api.send(&raw, r.thread.as_deref()).expect("reply");
        eprintln!("replied {id2}");
    }

    /// The app itself without a window, run for a while.
    fn run(ctx: &egui::Context, app: &mut App, secs: f64, until: impl Fn(&App) -> bool) -> bool {
        use crate::backend::App as _;
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f64() < secs {
            let raw = egui::RawInput { time: Some(EPOCH.elapsed().as_secs_f64() + 10.0), ..Default::default() };
            ctx.run_ui(raw, |ui| app.logic(ui.ctx())).textures_delta.clear();
            if until(app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }
    static EPOCH: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);

    fn find(api: &crate::api::Api, label: &str, subject: &str) -> Vec<Message> {
        let (t, _, _) = api.threads(&[label], "", None, 6).expect("list");
        t.iter().filter(|t| t.subject.contains("gmail-rs test")).flat_map(|t| api.thread(&t.id).expect("thread").messages).filter(|m| m.has(label) && m.subject.contains(subject)).collect()
    }

    fn unsaved() -> usize {
        std::fs::read_dir(crate::config::data_dir().join("unsaved")).map_or(0, |d| d.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json")).count())
    }

    /// Sending, saving and closing against real Gmail, only to yourself. Leaves the sent mails
    /// in the mailbox; deletes its drafts. Uses a scratch settings folder (`GM_LIVE_DIR`).
    /// `GM_SEND_TEST=<your address> GM_LIVE_DIR=<empty folder> build.ps1 "test -- --ignored live_round --nocapture" -Debug`
    #[test]
    #[ignore]
    fn live_round() {
        use crate::backend::App as _;
        use crate::model::{DRAFT, SENT};
        let (Ok(email), Ok(dir)) = (std::env::var("GM_SEND_TEST"), std::env::var("GM_LIVE_DIR")) else { return };
        let mut s = crate::config::Settings::load();
        let client = crate::config::load_client().expect("client");
        unsafe {
            std::env::set_var("GMAIL_CLIENT_ID", &client.id);
            std::env::set_var("GMAIL_CLIENT_SECRET", &client.secret);
            std::env::set_var("APPDATA", &dir);
            std::env::set_var("LOCALAPPDATA", &dir);
        }
        assert!(crate::config::data_dir().starts_with(&dir));
        s.accounts.retain(|a| a.email.eq_ignore_ascii_case(&email));
        s.active = email.clone();
        s.notifications = false;
        s.undo_send = 5;
        s.save();
        let info = s.accounts[0].clone();
        let api = crate::api::Api::new(client, crate::auth::stored_refresh_token(&info.email).expect("token"));
        let tag = format!("{:x}", chrono::Local::now().timestamp());
        let new = |id: u64, what: &str| {
            let mut c = Compose::new(id, &info, "");
            c.to = info.email.clone();
            c.subject = format!("gmail-rs test {tag}: {what}");
            c
        };
        let ctx = egui::Context::default();
        let start = || {
            let mut a = App::new(&ctx);
            run(&ctx, &mut a, 0.2, |_| false); // sets the clock
            a
        };
        let txt = "שלום\r\nnotes\r\n".as_bytes().to_vec();
        let bin: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();

        let check = |m: &Message| {
            for (name, data) in [("הערות.txt", &txt), ("data.bin", &bin)] {
                let a = m.attachments.iter().find(|a| a.filename == name).unwrap_or_else(|| panic!("{name} missing in {:?}", m.attachments.iter().map(|a| &a.filename).collect::<Vec<_>>()));
                let got = a.data.clone().map_or_else(|| api.attachment(&m.id, &a.id), Ok).expect("attachment");
                assert!(got == *data, "{name} differs");
            }
        };
        // Gmail allows so many requests a minute: parts 1-3 and 4-6 run separately
        // (`GM_LIVE_PART=b` for the second half, which forwards the first half's mail)
        let second = std::env::var("GM_LIVE_PART").is_ok_and(|p| p == "b");
        if !second {
        // 1. send, through the Undo countdown
        let mut app = start();
        let mut c = new(1001, "formatting and files");
        c.body = "Bold here, link there.\nmilk\neggs\nשלום, זו שורה בעברית עם English.".into();
        c.rich.at.resize(c.body.chars().count(), 0);
        c.rich.toggle(BOLD, (0, 4));
        let end = c.rich.set_link(&mut c.body, (11, 15), "link", "https://example.com/?a=1&b=2");
        assert_eq!(end, 15);
        c.rich.toggle_list(&mut c.body, (23, 32), false);
        c.files.push(("הערות.txt".into(), "text/plain".into(), txt.clone()));
        c.files.push(("data.bin".into(), "application/octet-stream".into(), bin.clone()));
        app.send(c);
        assert!(!run(&ctx, &mut app, 2.0, |a| a.sends.is_empty()), "waits for Undo");
        let t0 = std::time::Instant::now();
        let done = run(&ctx, &mut app, 60.0, |a| a.sends.is_empty() && a.hub.busy.load(std::sync::atomic::Ordering::SeqCst) == 0);
        eprintln!("1 took {:?}; waiting: {}, busy: {}", t0.elapsed(), app.sends.len(), app.hub.busy.load(std::sync::atomic::Ordering::SeqCst));
        assert!(done);
        run(&ctx, &mut app, 1.0, |_| false);
        assert!(app.composes.is_empty(), "came back: {:?}", app.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>());
        std::thread::sleep(std::time::Duration::from_secs(3));
        let sent = find(&api, SENT, &format!("{tag}: formatting"));
        assert_eq!(sent.len(), 1);
        let first = sent[0].clone();
        let html = first.html.clone().unwrap();
        eprintln!("1 html: {html}");
        assert!(html.contains("<b>Bold</b>") && html.contains("https://example.com/?a=1&amp;b=2") && html.contains("<li") && html.contains("rtl"));
        check(&first);
        eprintln!("1 OK: sent with formatting and both files intact");

        // 2. drafts: saved while typing, updated in place, reopened the same, discarded
        let mut c = new(1002, "draft");
        c.body = "first version".into();
        c.files.push(("data.bin".into(), "application/octet-stream".into(), bin.clone()));
        c.touch(0.0);
        app.composes.push(c);
        assert!(run(&ctx, &mut app, 30.0, |a| a.composes[0].draft_id.is_some()), "draft saved: {}", app.composes[0].saved_note);
        assert_eq!(app.composes[0].saved_note, "Draft saved");
        keep::flush();
        assert_eq!(unsaved(), 0);
        let id = app.composes[0].draft_id.clone();
        let c = &mut app.composes[0];
        c.body = "second version\none\ntwo".into();
        c.rich.at = vec![0; c.body.chars().count()];
        c.rich.toggle_list(&mut c.body, (15, 22), true);
        c.rich.toggle(ITALIC, (0, 6));
        c.touch(0.0);
        let body = c.body.clone();
        assert!(run(&ctx, &mut app, 30.0, |a| a.composes[0].dirty_since.is_none() && !a.composes[0].saving));
        assert_eq!(app.composes[0].draft_id, id);
        let d = find(&api, DRAFT, &format!("{tag}: draft"));
        assert_eq!(d.len(), 1);
        app.composes.clear();
        app.edit_draft(0, &d[0]);
        assert!(run(&ctx, &mut app, 30.0, |a| a.composes[0].missing.is_empty() && a.composes[0].draft_id.is_some()));
        let c = &app.composes[0];
        assert_eq!(c.draft_id, id);
        assert_eq!(c.body, body);
        assert_eq!(c.rich.style_at(2) & ITALIC, ITALIC);
        assert!(c.files.len() == 1 && c.files[0].2 == bin);
        let cid = c.id;
        app.discard(cid);
        assert!(run(&ctx, &mut app, 30.0, |a| a.hub.busy.load(std::sync::atomic::Ordering::SeqCst) == 0));
        assert!(find(&api, DRAFT, &format!("{tag}: draft")).is_empty());
        eprintln!("2 OK: draft saved, updated, reopened with formatting and file, discarded");

        // 3. the window is closed right after typing
        let mut c = new(1003, "closing");
        c.body = "last words".into();
        c.touch(EPOCH.elapsed().as_secs_f64() + 10.0);
        app.composes.push(c);
        app.on_exit();
        let d = find(&api, DRAFT, &format!("{tag}: closing"));
        assert!(d.len() == 1 && d[0].html.as_deref().unwrap_or("").contains("last words"));
        assert_eq!(unsaved(), 0);
        api.delete_draft(&api.draft_for_message(&d[0].id).unwrap().unwrap()).unwrap();
        eprintln!("3 OK: closing right after typing saved the draft in Gmail");

            return;
        }
        let first = find(&api, SENT, ": formatting and files").remove(0);

        // 4. a forward, closed during "Undo", its attachments not downloaded yet
        let mut app = start();
        let mut c = Compose::reply(1004, &info, &first, Kind::Forward, "");
        c.to = info.email.clone();
        c.subject = format!("gmail-rs test {tag}: forwarded while closing");
        c.body = "See below.".into();
        for a in &first.attachments {
            c.files.push((a.filename.clone(), a.mime.clone(), vec![]));
            c.missing.push((first.id.clone(), a.id.clone(), a.filename.clone()));
        }
        assert_eq!(c.missing.len(), 2);
        app.send(c);
        app.on_exit();
        std::thread::sleep(std::time::Duration::from_secs(3));
        let f = find(&api, SENT, &format!("{tag}: forwarded"));
        assert_eq!(f.len(), 1);
        check(&f[0]);
        assert!(f[0].html.as_deref().unwrap().contains("Forwarded message"));
        assert_eq!(unsaved(), 0);
        eprintln!("4 OK: forwarded with both files, though closed before they were downloaded");

        // 5. a file that can't be downloaded: nothing is sent, the message comes back
        let mut app = start();
        let mut c = new(1005, "must not arrive");
        c.files.push(("gone.pdf".into(), "application/pdf".into(), vec![]));
        c.missing.push((first.id.clone(), "no-such-attachment".into(), "gone.pdf".into()));
        app.send(c);
        assert!(run(&ctx, &mut app, 60.0, |a| !a.composes.is_empty()));
        eprintln!("5 says: {:?}", app.toasts.iter().map(|t| t.text.clone()).collect::<Vec<_>>());
        app.on_exit();
        assert_eq!(unsaved(), 1);
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(find(&api, SENT, &format!("{tag}: must not")).is_empty());
        let mut app = start();
        assert!(app.composes.len() == 1 && app.composes[0].subject.contains("must not arrive"));
        let cid = app.composes[0].id;
        app.discard(cid);
        keep::flush();
        assert_eq!(unsaved(), 0);
        eprintln!("5 OK: not sent without its file, kept, and there again at the next start");

        // 6. closed with no connection to the account: kept here, saved in Gmail next time
        let mut c = new(1006, "offline");
        c.body = "written offline".into();
        c.touch(0.0);
        app.composes.push(c);
        app.accts[0].api = None;
        app.on_exit();
        assert_eq!(unsaved(), 1);
        let mut app = start();
        assert!(run(&ctx, &mut app, 30.0, |a| a.composes[0].draft_id.is_some()), "{}", app.composes[0].saved_note);
        let cid = app.composes[0].id;
        assert_eq!(find(&api, DRAFT, &format!("{tag}: offline")).len(), 1);
        app.discard(cid);
        app.on_exit();
        assert!(find(&api, DRAFT, &format!("{tag}: ")).is_empty(), "a draft was left over");
        assert_eq!(unsaved(), 0);
        eprintln!("6 OK: kept while offline, saved in Gmail at the next start");
    }
}
