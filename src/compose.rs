//! Writing mail: the "New Message" windows at the bottom right, and replies inside the open
//! conversation.

use crate::app::{App, now};
use crate::bidi::Tip;
use crate::config::AccountInfo;
use crate::model::{Address, Message, long_date};
use crate::theme::{bold, font, icon, icon_font};
use crate::widgets::{icon_btn, pill};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, RichText, Sense, Stroke, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    New,
    Reply,
    ReplyAll,
    Forward,
}

#[derive(Clone)]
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
        }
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
        c.body = m.text.clone().unwrap_or_else(|| crate::render::plain_text_of(&crate::render::Compiler::new(&[], false).compile(&crate::html::parse(m.html.as_deref().unwrap_or("")).root)));
        c.thread = (!m.thread_id.is_empty()).then(|| m.thread_id.clone());
        c.saved_note = "Draft".into();
        c.focus = if c.to.trim().is_empty() { 1 } else if c.subject.trim().is_empty() { 2 } else { 3 };
        c
    }

    pub fn is_blank(&self) -> bool {
        self.to.trim().is_empty() && self.subject.trim().is_empty() && self.body.trim().is_empty() && self.files.is_empty() && self.cc.trim().is_empty()
    }

    pub fn outgoing(&self) -> crate::mime::Outgoing {
        crate::mime::Outgoing {
            from: self.from.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            subject: self.subject.clone(),
            body: self.body.clone(),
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
}

impl App {
    /// Validates and sends one compose window.
    fn try_send(&mut self, id: u64) {
        let Some(p) = self.composes.iter().position(|c| c.id == id) else { return };
        let c = &self.composes[p];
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
        let c = self.composes.remove(p);
        self.send(c);
    }

    /// The fields of a message being written (shared by windows and inline replies).
    fn compose_fields(&mut self, ui: &mut egui::Ui, idx: usize, out: &mut Option<Out>, height: f32) {
        let pal = self.pal;
        let accounts: Vec<String> = self.accts.iter().map(|a| a.info.email.clone()).collect();
        let contacts: Vec<Address> = self.accts.iter().find(|a| a.info.email == self.composes[idx].from.email).map(|a| a.contacts.clone()).unwrap_or_default();
        let t = now(&self.ctx);
        let c = &mut self.composes[idx];
        let mut changed = false;
        let line = |ui: &mut egui::Ui| {
            let w = ui.available_width();
            let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
            ui.painter().rect_filled(r, 0.0, pal.line);
        };
        if accounts.len() > 1 && !c.inline {
            ui.horizontal(|ui| {
                ui.label(RichText::new("From").color(pal.faint));
                egui::ComboBox::from_id_salt(("from", c.id)).selected_text(&c.from.email).show_ui(ui, |ui| {
                    for (i, a) in accounts.iter().enumerate() {
                        if ui.selectable_label(*a == c.from.email, a).clicked() {
                            *out = Some(Out::From(i));
                        }
                    }
                });
            });
            line(ui);
        }
        let field = |ui: &mut egui::Ui, label: &str, text: &mut String, salt: &str, focus: bool, extra: Option<&mut bool>| -> egui::Response {
            let mut resp = None;
            ui.horizontal(|ui| {
                ui.label(crate::bidi::wt(ui, RichText::new(label).color(pal.faint)));
                let has_extra = extra.is_some();
                let w = ui.available_width() - if has_extra { 64.0 } else { 0.0 };
                let r = crate::bidi::text_edit(ui, text, font(14.0), false, salt, |t| t.frame(egui::Frame::NONE).desired_width(w).margin(Margin::symmetric(0, 6)));
                if focus {
                    r.request_focus();
                }
                if let Some(e) = extra {
                    if !*e && ui.add(egui::Button::new(RichText::new("Cc Bcc").color(pal.dim).size(13.0)).frame(false)).clicked() {
                        *e = true;
                    }
                }
                resp = Some(r);
            });
            line(ui);
            resp.unwrap()
        };
        let focus = std::mem::take(&mut c.focus);
        let to_resp = field(ui, "To", &mut c.to, &format!("to{}", c.id), focus == 1, Some(&mut c.show_cc));
        changed |= to_resp.changed();
        // Tab/Enter in To: finish the address (first suggestion if it's only part of one) and go
        // on to Subject, like Gmail (egui alone would move to the "Cc Bcc" button)
        let to_done = (to_resp.has_focus() || to_resp.lost_focus()) && ui.input(|i| (i.key_pressed(egui::Key::Tab) || i.key_pressed(egui::Key::Enter)) && !i.modifiers.shift);
        // suggestions from people in this account's mail
        if to_resp.has_focus() || to_done {
            let last = c.to.rsplit(',').next().unwrap_or("").trim().to_lowercase();
            let complete = last.split_once('@').is_some_and(|(u, d)| !u.is_empty() && d.contains('.'));
            if to_done {
                let hits: Vec<&Address> = if complete || last.len() < 2 { vec![] } else { contacts.iter().filter(|a| a.email.to_lowercase().contains(&last) || a.name.to_lowercase().contains(&last)).take(1).collect() };
                let mut parts: Vec<String> = c.to.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                if let Some(h) = hits.first() {
                    parts.pop();
                    parts.push(h.full());
                }
                if !parts.is_empty() {
                    c.to = parts.join(", ") + ", ";
                    changed = true;
                }
                c.focus = if !c.inline || c.kind == Kind::Forward { 2 } else { 3 };
                ui.ctx().request_repaint();
            } else if last.len() >= 2 {
                let hits: Vec<&Address> = contacts.iter().filter(|a| a.email.to_lowercase().contains(&last) || a.name.to_lowercase().contains(&last)).take(6).collect();
                // nothing to suggest when the address is already typed out in full
                let same = hits.len() == 1 && hits[0].email.eq_ignore_ascii_case(&last);
                if !hits.is_empty() && !same {
                    let pos = to_resp.rect.left_bottom();
                    let mut pick = None;
                    egui::Area::new(Id::new(("sugg", c.id))).fixed_pos(pos).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
                        Frame::popup(ui.style()).corner_radius(8.0).inner_margin(Margin::symmetric(0, 6)).show(ui, |ui| {
                            ui.set_width(360.0);
                            for a in hits {
                                let r = ui.add(egui::Button::new(crate::bidi::wt_ltr(ui, RichText::new(format!("{}  {}", a.name, a.email)).color(pal.text))).frame(false).min_size(vec2(360.0, 28.0)));
                                if r.clicked() {
                                    pick = Some(a.full());
                                }
                            }
                        });
                    });
                    if let Some(p) = pick {
                        let mut parts: Vec<String> = c.to.split(',').map(|s| s.trim().to_string()).collect();
                        parts.pop();
                        parts.push(p);
                        c.to = parts.join(", ") + ", ";
                        changed = true;
                    }
                }
            }
        }
        if c.show_cc {
            changed |= field(ui, "Cc", &mut c.cc, &format!("cc{}", c.id), false, None).changed();
            changed |= field(ui, "Bcc", &mut c.bcc, &format!("bcc{}", c.id), false, None).changed();
        }
        if !c.inline || c.kind == Kind::Forward {
            ui.horizontal(|ui| {
                let w = ui.available_width();
                let r = crate::bidi::text_edit(ui, &mut c.subject, font(14.0), false, &format!("subj{}", c.id), |t| t.frame(egui::Frame::NONE).desired_width(w).hint_text("Subject").margin(Margin::symmetric(0, 6)));
                if focus == 2 {
                    r.request_focus();
                }
                changed |= r.changed();
            });
            line(ui);
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt(("body", c.id)).max_height(height).min_scrolled_height(height.min(120.0)).show(ui, |ui| {
            let w = ui.available_width();
            let r = crate::bidi::text_edit(ui, &mut c.body, font(14.0), true, &format!("body{}", c.id), |t| t.frame(egui::Frame::NONE).desired_width(w).desired_rows(if c.inline { 5 } else { 12 }).lock_focus(true));
            if focus == 3 {
                r.request_focus();
                // put the cursor at the start (above the signature)
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
                    st.store(ui.ctx(), r.id);
                }
            }
            changed |= r.changed();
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
        });
        if !c.files.is_empty() {
            ui.add_space(4.0);
            for (i, (name, _, data)) in c.files.iter().enumerate() {
                Frame::new().fill(pal.chip).corner_radius(4.0).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::bidi::wt(ui, RichText::new(name).color(pal.link).strong()));
                        if !data.is_empty() {
                            ui.label(crate::bidi::wt(ui, RichText::new(format!("({})", crate::model::human_size(data.len() as u64))).color(pal.faint)));
                        }
                        if ui.add(egui::Button::new(RichText::new(icon::CLOSE).font(icon_font(10.0)).color(pal.dim)).frame(false)).clicked() {
                            *out = Some(Out::Remove(i));
                        }
                    });
                });
            }
        }
        if changed {
            c.dirty_since = Some(t);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let send = pill(ui, "Send", None, pal.accent, pal.accent_text);
            if send.clicked() || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter)) && (to_resp.has_focus() || ui.memory(|m| m.focused().is_some())) {
                *out = Some(Out::Send);
            }
            if icon_btn(ui, icon::ATTACH, "Attach files", 18.0, pal.dim).clicked() {
                *out = Some(Out::Attach);
            }
            ui.label(crate::bidi::wt(ui, RichText::new(&c.saved_note).color(pal.faint).size(12.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, icon::DELETE, "Discard draft", 18.0, pal.dim).clicked() {
                    *out = Some(Out::Discard);
                }
            });
        });
    }

    fn compose_out(&mut self, id: u64, out: Out) {
        match out {
            Out::Send => self.try_send(id),
            Out::Discard => self.discard(id),
            Out::Close => {
                // closing keeps it as a draft (already saved or saved now)
                if let Some(p) = self.composes.iter().position(|c| c.id == id) {
                    let c = &mut self.composes[p];
                    if c.is_blank() {
                        self.composes.remove(p);
                    } else if c.dirty_since.is_some() || c.draft_id.is_none() {
                        // saved by autosave next frame, then removed
                        c.dirty_since = Some(-100.0);
                        c.closing = true;
                    } else {
                        self.composes.remove(p);
                        self.toast("Draft saved.", None);
                    }
                }
            }
            Out::Attach => {
                for path in crate::sys::pick_files() {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match std::fs::read(&path) {
                        Ok(data) if data.len() <= 25 * 1024 * 1024 => {
                            if let Some(c) = self.composes.iter_mut().find(|c| c.id == id) {
                                let mime = crate::mime::mime_for(&name).to_string();
                                c.files.push((name, mime, data));
                                c.dirty_since = Some(now(&self.ctx));
                            }
                        }
                        Ok(_) => {
                            self.toast(format!("{name} is larger than 25 MB."), None);
                        }
                        Err(e) => {
                            self.toast(format!("Couldn't read {name}: {e}"), None);
                        }
                    }
                }
            }
            Out::Remove(i) => {
                if let Some(c) = self.composes.iter_mut().find(|c| c.id == id) {
                    if i < c.files.len() {
                        let name = c.files.remove(i).0;
                        c.missing.retain(|m| m.2 != name);
                    }
                }
            }
            Out::From(i) => {
                let info = self.accts.get(i).map(|a| a.info.clone());
                if let (Some(info), Some(c)) = (info, self.composes.iter_mut().find(|c| c.id == id)) {
                    c.from = Address { name: info.name, email: info.email };
                    c.draft_id = None;
                }
            }
        }
    }

    /// Finishes closing windows whose draft was saved.
    fn reap_closed(&mut self) {
        let done: Vec<(u64, bool)> = self.composes.iter().filter(|c| c.closing && !c.saving && c.dirty_since.is_none()).map(|c| (c.id, c.draft_id.is_some())).collect();
        for (id, saved) in done {
            self.composes.retain(|c| c.id != id);
            self.toast(if saved { "Draft saved." } else { "Couldn't save the draft." }, None);
        }
    }

    /// The inline reply in the open conversation, if any.
    pub fn inline_compose_ui(&mut self, ui: &mut egui::Ui) {
        let Some(idx) = self.composes.iter().position(|c| c.inline) else { return };
        let pal = self.pal;
        let id = self.composes[idx].id;
        let mut out = None;
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            let info = self.acct().map(|a| a.info.clone()).unwrap_or_default();
            crate::widgets::avatar(ui, &mut self.images, r, &info.name, &info.email, &info.picture);
            ui.add_space(8.0);
            let w = ui.available_width() - 16.0;
            Frame::new().fill(pal.panel).corner_radius(8.0).stroke(Stroke::new(1.0, pal.line)).shadow(egui::epaint::Shadow { offset: [0, 1], blur: 6, spread: 0, color: Color32::from_black_alpha(40) }).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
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
            });
        });
        if let Some(o) = out {
            self.compose_out(id, o);
        }
    }

    /// The floating windows, docked at the bottom right like Gmail's.
    pub fn compose_windows(&mut self, ctx: &egui::Context) {
        self.reap_closed();
        let pal = self.pal;
        let screen = ctx.content_rect();
        let mut right = screen.right() - 16.0;
        let ids: Vec<u64> = self.composes.iter().filter(|c| (!c.inline || self.open.is_none()) && !c.closing).map(|c| c.id).rev().collect();
        for id in ids {
            let Some(idx) = self.composes.iter().position(|c| c.id == id) else { continue };
            if self.composes[idx].inline && self.open.is_none() {
                self.composes[idx].inline = false;
            }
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
                        ui.painter().rect_filled(bar, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, if pal.dark { crate::theme::hex(0x37393b) } else { crate::theme::hex(0xf2f6fc) });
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
                                let body_h = (h - 40.0 - 170.0).max(80.0);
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

