//! The open conversation, as in Gmail: subject, every message (older ones folded), attachments,
//! answers being written right under the message they answer, and the Reply buttons.

use crate::app::{Act, App, Change, Popup};
use crate::bidi::Tip;
use crate::compose::Kind;
use crate::layout::{Body, View};
use crate::mail::Folder;
use crate::model::*;
use crate::render::Compiler;
use crate::theme::{bold, font, hex, icon, icon_font, label_colors};
use crate::widgets::{Rows, avatar, hline, icon_at, outline, round_btn, thousands, tool_btn, tool_gap};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, pos2, vec2};

/// Where the text starts (the pictures of the senders are left of it), and the room right of it.
pub const LEFT: f32 = 72.0;
pub const RIGHT: f32 = 24.0;

/// The color and the letters that stand for a kind of file.
fn badge(name: &str) -> (Color32, String) {
    let ext = name.rsplit_once('.').map_or("", |x| x.1).to_uppercase();
    let color = match ext.as_str() {
        "PDF" => hex(0xea4335),
        "DOC" | "DOCX" | "ODT" | "RTF" => hex(0x4285f4),
        "XLS" | "XLSX" | "CSV" | "ODS" => hex(0x34a853),
        "PPT" | "PPTX" | "ODP" => hex(0xfbbc04),
        "ZIP" | "RAR" | "7Z" | "TAR" | "GZ" => hex(0x5f6368),
        "MP3" | "WAV" | "M4A" | "OGG" | "FLAC" => hex(0xf4511e),
        "MP4" | "MOV" | "AVI" | "MKV" | "WEBM" => hex(0xd93025),
        "ICS" => hex(0x4285f4),
        _ => hex(0x80868b),
    };
    (color, if ext.is_empty() || ext.len() > 4 { "FILE".into() } else { ext })
}

impl App {
    pub fn reader_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(open) = self.open.clone() else { return };
        self.reader_toolbar(ui, &open);
        let Some(thread) = self.shown_thread(&open) else {
            if let Some(e) = &self.thread_error {
                ui.add_space(40.0);
                let e = e.clone();
                ui.vertical_centered(|ui| {
                    ui.label(crate::bidi::wt(ui, RichText::new(crate::sending::plain(&e)).color(pal.dim)));
                    if crate::api::is_temporary(&e) {
                        ui.add_space(6.0);
                        if crate::widgets::link(ui, &pal, None, "Try again").clicked() {
                            self.thread_error = None;
                            self.open_thread_quiet(&open);
                        }
                    }
                });
            } else {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(28.0).color(pal.accent)));
            }
            return;
        };
        let me = self.me();
        // Emoji reactions show under the message they react to, not as messages of their own. An
        // unsent answer opens by itself once the conversation is loaded; until then it isn't
        // shown, so that nothing jumps.
        let settled = self.drafts_opened.as_deref() == Some(open.as_str()) || self.local.scheduled_in(&me, &open).is_some();
        let msgs: Vec<&Message> = thread.messages.iter().filter(|m| !crate::more::hidden_reaction(&thread, m) && (settled || !m.has(DRAFT))).collect();
        let last = msgs.iter().rev().find(|m| !m.has(DRAFT)).copied();
        let focus = self.msg_focus.and_then(|i| self.shown_messages().get(i).cloned());
        // answers being written, and the message each belongs under
        let mut cards: Vec<(u64, String)> = self.composes.iter().filter(|c| c.inline && !c.closing && c.quick().is_none() && c.from.email == me && c.thread.as_deref() == Some(open.as_str())).map(|c| (c.id, c.answers.clone())).collect();
        for c in &mut cards {
            if !msgs.iter().any(|m| m.id == c.1) {
                c.1 = last.map(|m| m.id.clone()).unwrap_or_default();
            }
        }
        let mut area = egui::ScrollArea::vertical().id_salt(("reader", &open)).auto_shrink([false, false]);
        // Reading goes on at the first unread message, or at the newest one (the first of all has
        // the subject above it).
        let coming = self.accts.get(self.cur).and_then(|a| a.threads.get(&open)).is_some_and(|t| self.lacks_newest(self.cur, t));
        let start = msgs.iter().find(|m| self.was_unread.contains(&m.id)).copied().or(last).map(|m| m.id.clone()).filter(|_| self.start > 0 && !coming);
        let first = msgs.first().map(|m| &m.id);
        if self.start == 2 {
            area = area.vertical_scroll_offset(0.0);
        }
        self.start = if start.is_some() { 0 } else { self.start.min(1) };
        let start = start.filter(|m| first != Some(m));
        let out = area.show(ui, |ui| {
            let by = std::mem::take(&mut self.reader_scroll);
            if by != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -by));
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(8.0);
            self.subject_ui(ui, &open, &thread, msgs.len());
            ui.add_space(14.0);
            self.status_ui(ui, &open);
            self.hidden_ui(ui, &thread);
            self.invite_ui(ui, &thread);
            let n = msgs.len();
            let answered = |m: &Message| cards.iter().any(|c| c.1 == m.id);
            // the middle of a long conversation is folded ("3 older messages")
            let fold = n > 4 && !self.show_all_msgs;
            let mut k = 0;
            while k < n {
                if fold && k == 1 {
                    let end = n - 2;
                    let hidden = (1..end).filter(|i| !self.expanded.contains(&msgs[*i].id) && !answered(msgs[*i])).count();
                    if hidden >= 2 {
                        if folded_line(ui, hidden, &pal).tip(format!("Show {hidden} older messages")).clicked() {
                            self.show_all_msgs = true;
                        }
                        for i in 1..end {
                            if self.expanded.contains(&msgs[i].id) || answered(msgs[i]) {
                                self.message_ui(ui, msgs[i], false, focus.as_ref() == Some(&msgs[i].id), start.as_ref() == Some(&msgs[i].id));
                                self.cards_ui(ui, &cards, msgs[i]);
                            }
                        }
                        k = end;
                        continue;
                    }
                }
                self.message_ui(ui, msgs[k], k + 1 == n && !coming, focus.as_ref() == Some(&msgs[k].id), start.as_ref() == Some(&msgs[k].id));
                self.cards_ui(ui, &cards, msgs[k]);
                k += 1;
            }
            if coming {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(24.0).color(pal.accent)));
                ui.add_space(24.0);
                return;
            }
            match last {
                Some(m) if !answered(m) => self.answer_row(ui, m),
                // (nothing but a draft, or nothing yet)
                None => cards.iter().for_each(|c| self.reply_card(ui, c.0)),
                _ => {}
            }
            ui.add_space(40.0);
        });
        // (somebody scrolls already)
        if self.start == 1 && out.state.offset().y != 0.0 {
            self.start = 0;
        }
        // an answer came, and it's out of sight
        self.unseen.retain(|u| msgs.iter().any(|m| m.id == *u));
        if let Some(first) = self.unseen.first().cloned() {
            let n = self.unseen.len();
            let g = crate::bidi::no_wrap(ui.painter(), if n == 1 { "1 new message".to_string() } else { format!("{n} new messages") }, crate::theme::medium(14.0), pal.accent_text);
            let r = Rect::from_center_size(pos2(out.inner_rect.center().x, out.inner_rect.bottom() - 38.0), g.size() + vec2(58.0, 0.0));
            let r = Rect::from_center_size(r.center(), vec2(r.width(), 36.0));
            let resp = ui.interact(r, Id::new("new_messages"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(r.translate(vec2(0.0, 1.5)).expand(1.0), CornerRadius::same(19), Color32::from_black_alpha(70));
            ui.painter().rect_filled(r, CornerRadius::same(18), if resp.hovered() { pal.accent.gamma_multiply(0.92) } else { pal.accent });
            crate::bidi::text(ui.painter(), pos2(r.left() + 24.0, r.center().y), Align2::CENTER_CENTER, icon::DOWN, icon_font(15.0), pal.accent_text);
            ui.painter().galley(pos2(r.left() + 40.0, r.center().y - g.size().y / 2.0), g, pal.accent_text);
            if resp.clicked() {
                self.scroll_to_msg = Some(first);
            }
        }
    }

    /// "1 deleted message in this conversation. View message or delete forever."
    fn hidden_ui(&mut self, ui: &mut egui::Ui, t: &Thread) {
        let pal = self.pal;
        let n = t.hidden;
        if n == 0 {
            return;
        }
        let bin = self.bin() == Some(true);
        let what = if n == 1 { "message" } else { "messages" };
        text_row(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let text = |s: String| RichText::new(s).font(font(13.0)).color(pal.dim);
            let link = |ui: &mut egui::Ui, s: &str| ui.add(egui::Button::new(RichText::new(s).font(font(13.0)).color(pal.link)).frame(false)).clicked();
            ui.label(text(if bin { format!("{n} {what} in this conversation {} in the trash.", if n == 1 { "isn't" } else { "aren't" }) } else { format!("{n} deleted {what} in this conversation.") }));
            if link(ui, &format!("View {what}")) {
                self.acts.push(Act::ShowHidden);
            }
            if !bin {
                ui.label(text("or".into()));
                if link(ui, "delete forever") {
                    self.popup = Some(Popup::Confirm { title: "", text: format!("{} will be gone for good. Are you sure?", if n == 1 { "This message".to_string() } else { format!("These {n} messages") }), ok: "Delete forever".into(), act: Act::DeleteHidden(t.id.clone()) });
                }
            }
        });
        ui.add_space(10.0);
    }

    fn cards_ui(&mut self, ui: &mut egui::Ui, cards: &[(u64, String)], m: &Message) {
        for (id, _) in cards.iter().filter(|c| c.1 == m.id) {
            self.reply_card(ui, *id);
            ui.add_space(12.0);
        }
    }

    fn reader_toolbar(&mut self, ui: &mut egui::Ui, open: &str) {
        let pal = self.pal;
        ui.add_space(4.0);
        self.tool_at = [None, None, None, Some(ui.cursor().min + vec2(70.0, 44.0))];
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.spacing_mut().item_spacing.x = tool_gap(ui);
            ui.add_space(8.0);
            let back = tool_btn(ui, icon::BACK, &self.back_to_list(), pal.dim);
            self.first_tool(&back);
            if back.clicked() {
                self.acts.push(Act::CloseThread);
            }
            ui.add_space(8.0);
            self.bulk_actions(ui, vec![open.to_string()]);
            if ui.available_width() < 76.0 {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                let ids = self.thread_ids_in_view();
                let pos = ids.iter().position(|x| x == open);
                let (page, size, est) = self.list().map_or((0, 50, 0), |l| (l.page, self.s.page_size as usize, l.est));
                let older = pos.is_some_and(|p| p + 1 < ids.len());
                let newer = pos.is_some_and(|p| p > 0);
                if tool_btn(ui, icon::RIGHT, "Older", if older { pal.dim } else { pal.line }).clicked() && older {
                    self.acts.push(Act::Neighbor(1));
                }
                if tool_btn(ui, icon::LEFT, "Newer", if newer { pal.dim } else { pal.line }).clicked() && newer {
                    self.acts.push(Act::Neighbor(-1));
                }
                if let Some(p) = pos {
                    ui.add_space(8.0);
                    let text = format!("{} of {}", thousands((page * size + p + 1) as u32), thousands(est.max(ids.len() as u32)));
                    let g = crate::bidi::no_wrap(ui.painter(), text, font(12.0), pal.dim);
                    if ui.available_width() > g.size().x {
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        ui.painter().galley(r.min, g, pal.dim);
                    }
                }
            });
        });
    }

    /// "Back to Inbox"
    fn back_to_list(&self) -> String {
        match &self.folder {
            Folder::Search(_) => "Back to search results (u)".into(),
            Folder::Unified(q) if !q.is_empty() => "Back to search results (u)".into(),
            f => format!("Back to {} (u)", f.title(self.labels_here())),
        }
    }

    /// The subject with the conversation's labels, and at its right "Expand all" and "Print all".
    fn subject_ui(&mut self, ui: &mut egui::Ui, open: &str, thread: &Thread, n: usize) {
        let pal = self.pal;
        let (top, right) = (ui.cursor().top(), ui.max_rect().right());
        let icons = if n > 1 { 2.0 } else { 1.0 };
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - icons * 40.0 + 8.0).max(200.0));
            text_row(ui, |ui| {
                let subject = if thread.subject.trim().is_empty() { "(no subject)".to_string() } else { thread.subject.clone() };
                let w = ui.available_width();
                if crate::bidi::has_rtl(&subject) {
                    let g = ui.painter().layout_job(crate::bidi::job(ui.painter(), &subject, egui::TextFormat::simple(font(22.0), pal.text), w, 4));
                    // only as wide as the text, so the label chips follow it like in Gmail
                    let (r, _) = ui.allocate_exact_size(vec2(g.size().x.min(w), g.size().y), Sense::hover());
                    let x = if g.job.halign == Align::RIGHT { r.right() } else { r.left() };
                    ui.painter().galley(pos2(x, r.top()), g, pal.text);
                } else {
                    ui.add(egui::Label::new(crate::bidi::wt(ui, RichText::new(&subject).font(font(22.0)).color(pal.text))).wrap());
                }
                ui.add_space(8.0);
                let tl = thread.labels();
                let mut shown: Vec<(String, String, Color32, Color32)> = vec![];
                if tl.iter().any(|l| l == INBOX) {
                    shown.push((INBOX.into(), "Inbox".into(), pal.chip, pal.dim));
                }
                for l in self.acct().iter().flat_map(|a| a.labels.iter()).filter(|l| !l.system && tl.contains(&l.id)) {
                    let (bg, fg) = label_colors(l, &pal);
                    shown.push((l.id.clone(), l.name.clone(), bg, fg));
                }
                for (id, name, bg, fg) in shown {
                    let (go, off) = crate::widgets::label_chip(ui, &name, &format!("Remove label {name} from this conversation"), bg, fg);
                    if go {
                        self.acts.push(Act::Go(if id == INBOX { Folder::Inbox } else { Folder::Label(id.clone()) }));
                    }
                    if off {
                        // (out of the inbox is archived)
                        self.acts.push(if id == INBOX {
                            Act::Archive(vec![open.to_string()])
                        } else {
                            let drop = self.folder.home_label() == Some(id.as_str());
                            Act::Modify { ids: vec![open.to_string()], add: vec![], remove: vec![id.clone()], toast: Some(crate::top::relabelled(1, "removed from", &name)), drop, undo: true }
                        });
                    }
                }
            });
        });
        let spot = |k: f32| Rect::from_center_size(pos2(right - 26.0 - k * 40.0, top + 15.0), vec2(36.0, 36.0));
        if icon_at(ui, spot(0.0), Id::new(("print", open)), icon::PRINT, "Print all", 15.0, pal.dim, pal.hover).clicked() {
            self.acts.push(Act::Print(open.to_string()));
        }
        if n > 1 {
            let msgs = self.shown_messages();
            let all = msgs.iter().all(|m| self.expanded.contains(m));
            let (ic, tip) = if all { (icon::FOLD_ALL, "Collapse all (:)") } else { (icon::UNFOLD_ALL, "Expand all (;)") };
            if icon_at(ui, spot(1.0), Id::new(("expand", open)), ic, tip, 15.0, pal.dim, pal.hover).clicked() {
                self.expand_all(!all);
            }
        }
    }

    /// Reply, Reply all, Forward and "Add reaction" under the last message.
    fn answer_row(&mut self, ui: &mut egui::Ui, m: &Message) {
        let pal = self.pal;
        ui.add_space(16.0);
        text_row(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let kinds = [("Reply", icon::REPLY, Kind::Reply), ("Reply all", icon::REPLY_ALL, Kind::ReplyAll), ("Forward", icon::FORWARD, Kind::Forward)];
            for (name, ic, kind) in kinds {
                if (kind != Kind::ReplyAll || self.many(m)) && outline(ui, name, Some(ic), pal.faint, pal.dim).clicked() {
                    self.acts.push(Act::Reply(m.id.clone(), kind));
                }
            }
            if self.can_react(m) {
                let resp = round_btn(ui, icon::SMILE, 36.0, pal.faint, pal.dim).tip("Add emoji reaction");
                self.emoji_menu(&resp, &m.id);
            }
        });
    }

    /// Whether answering everybody is more than answering the sender.
    fn many(&self, m: &Message) -> bool {
        let me = self.me();
        let mut who: Vec<&str> = m.to.iter().chain(&m.cc).chain([&m.from]).map(|a| a.email.as_str()).filter(|e| !crate::compose::same_mailbox(e, &me)).collect();
        who.sort_by_key(|e| e.to_lowercase());
        who.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        who.len() > 1
    }

    /// `last`: there's none after it. `focus`: n and p are at it. `start`: reading goes on here.
    fn message_ui(&mut self, ui: &mut egui::Ui, m: &Message, last: bool, focus: bool, start: bool) {
        let pal = self.pal;
        let expanded = self.expanded.contains(&m.id);
        let draft = m.has(DRAFT);
        let scheduled = draft && self.local.scheduled_in(&self.me(), &m.thread_id).is_some();
        ui.push_id(&m.id, |ui| {
            let (hr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
            if self.scroll_to_msg.as_deref() == Some(m.id.as_str()) {
                self.scroll_to_msg = None;
                ui.scroll_to_rect(hr, Some(Align::TOP));
            }
            // where n / p are
            if focus {
                ui.painter().rect_filled(Rect::from_min_size(hr.left_top() + vec2(0.0, 6.0), vec2(3.0, 48.0)), 1.5, pal.accent);
            }
            self.header_ui(ui, hr, m, expanded);
            // it's read once it can be seen by somebody
            if self.unseen.contains(&m.id) && ui.is_rect_visible(hr.shrink2(vec2(0.0, 12.0))) && ui.input(|i| i.focused) {
                self.unseen.retain(|u| *u != m.id);
                self.label_message(&self.me(), &m.thread_id, &[m.id.clone()], Change::Read);
            }
            if resp.clicked() {
                if draft && !scheduled {
                    // go on writing it, here in its place
                    if let Some(t) = self.shown_now().cloned() {
                        self.open_drafts(self.cur, &t);
                    }
                    if let Some(c) = self.composes.iter_mut().find(|c| c.draft.is_message(&m.id)) {
                        c.focus = 3;
                    }
                } else if !expanded {
                    self.expanded.insert(m.id.clone());
                } else if !last {
                    self.expanded.remove(&m.id);
                }
            }
            if expanded && !(draft && !scheduled) {
                self.content_ui(ui, m);
                ui.add_space(12.0);
            }
            // (as long as all of it can be seen, the subject may be seen as well)
            if start && ui.cursor().top() > ui.clip_rect().bottom() {
                ui.scroll_to_rect_animation(hr.translate(vec2(0.0, -4.0)), Some(Align::TOP), egui::style::ScrollAnimation::none());
                // (this frame is done again before it's shown, so nobody sees the beginning first)
                ui.ctx().request_discard("a conversation opens further down");
            }
            if !last {
                hline(ui, crate::theme::mix(pal.panel, pal.line, 0.55));
            }
        });
    }

    /// A message's first two lines: the sender's picture and name, who it went to (or the start of
    /// the text, if it's folded), and at the right the date and the buttons.
    pub(crate) fn header_ui(&mut self, ui: &mut egui::Ui, hr: Rect, m: &Message, expanded: bool) {
        let pal = self.pal;
        let me = self.me();
        let draft = m.has(DRAFT);
        let out = m.id.starts_with("out:");
        // (a mail that's a file: there's nothing to be done with it but reading)
        let file = m.id.starts_with("eml:");
        // --- the right side first: the names get what's left
        let cy = hr.top() + 20.0;
        let mut x = hr.right() - 26.0;
        let spot = |x: f32| Rect::from_center_size(pos2(x, cy), vec2(36.0, 36.0));
        if expanded && !draft && !file {
            let more = icon_at(ui, spot(x), Id::new(("more", &m.id)), icon::MORE_V, "More", 14.0, pal.dim, pal.hover);
            self.message_menu(&more, m);
            x -= 40.0;
            if icon_at(ui, spot(x), Id::new(("reply", &m.id)), icon::REPLY, "Reply", 14.0, pal.dim, pal.hover).clicked() {
                self.acts.push(Act::Reply(m.id.clone(), Kind::Reply));
            }
            x -= 40.0;
            if self.can_react(m) {
                self.react_button(ui, spot(x), m);
                x -= 40.0;
            }
        }
        if !draft && !file {
            let starred = m.has(STARRED);
            let star = icon_at(ui, spot(x), Id::new(("mstar", &m.id)), if starred { icon::STAR_FILL } else { icon::STAR }, if starred { "Starred" } else { "Not starred" }, 14.0, if starred { pal.star } else { pal.dim }, pal.hover);
            if star.clicked() && out {
                self.star_sending(&m.id, !starred);
            } else if star.clicked() {
                self.star_message(&m.thread_id, &m.id, !starred);
            }
            x -= 30.0;
        }
        let state = if out { self.out_state(&m.id) } else { None };
        let (when, color) = match &state {
            Some((_, true)) => ("Not sent yet".to_string(), pal.red),
            Some((text, false)) => (text.clone(), pal.dim),
            None if m.date == 0 => (String::new(), pal.dim),
            None => (long_date(m.date), pal.dim),
        };
        let nx = hr.left() + LEFT;
        let mut g = crate::bidi::no_wrap(ui.painter(), when, font(12.0), color);
        // (the name needs some room, too)
        if m.date != 0 && state.is_none() && x - g.size().x - 12.0 - nx < 90.0 {
            g = crate::bidi::no_wrap(ui.painter(), list_date(m.date), font(12.0), color);
        }
        if x - g.size().x - 12.0 - nx < 40.0 {
            g = crate::bidi::truncated(ui.painter(), g.text().to_string(), font(12.0), color, (x - 52.0 - nx).max(1.0));
        }
        let dr = Rect::from_min_size(pos2(x - g.size().x, cy - g.size().y / 2.0), g.size());
        ui.painter().galley(dr.min, g, color);
        let exact = |ms: i64| if ms == 0 { String::new() } else { local(ms).format("%b %-d, %Y, %-I:%M %p").to_string() };
        if m.date != 0 {
            ui.interact(dr, Id::new(("date", &m.id)), Sense::hover()).tip(state.as_ref().map_or_else(|| exact(m.date), |s| s.0.clone()));
        }
        let mut end = dr.left() - 12.0;
        if m.attachments.iter().any(|a| !a.inline) && !file {
            crate::bidi::text(ui.painter(), pos2(end - 4.0, cy), Align2::CENTER_CENTER, icon::ATTACHED, icon_font(12.0), pal.dim);
            end -= 24.0;
        }
        // --- the sender
        let ar = Rect::from_center_size(pos2(hr.left() + 36.0, hr.top() + 28.0), vec2(40.0, 40.0));
        let pic = if m.from.email.eq_ignore_ascii_case(&me) { self.acct().map(|a| a.info.picture.clone()).unwrap_or_default() } else { String::new() };
        avatar(ui, &mut self.images, ar, &m.from.name, &m.from.email, &pic);
        let room = (end - nx).max(40.0);
        let name = if draft { "Draft".to_string() } else if m.from.name.is_empty() { m.from.email.clone() } else { m.from.name.clone() };
        let ng = crate::bidi::truncated(ui.painter(), &name, bold(14.0), if draft { pal.red } else { pal.text }, room);
        let nr = Rect::from_min_size(pos2(nx, hr.top() + 10.0), ng.size());
        ui.painter().galley(nr.min, ng, pal.text);
        if !expanded || draft {
            // folded: the start of the text on the second line
            let g = crate::bidi::truncated(ui.painter(), &m.snippet, font(13.0), pal.dim, hr.right() - 26.0 - nx);
            ui.painter().galley(pos2(nx, hr.top() + 31.0), g, pal.dim);
            return;
        }
        // a click on the sender's name or picture: their card, to write to them, copy the
        // address or find their other mail (a click, not hover: nothing pops up by itself)
        let who = ui.interact(nr.union(ar), Id::new(("who", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if who.hovered() {
            ui.painter().hline(nr.x_range(), nr.bottom() - 1.0, Stroke::new(1.0, pal.text));
        }
        self.person_card(&who, &name, &m.from.email, &pic);
        let mut ax = nr.right() + 6.0;
        if !m.from.name.is_empty() {
            let g = crate::bidi::truncated(ui.painter(), format!("<{}>", m.from.email), font(12.0), pal.dim, (end - ax).max(0.0));
            if end - ax > 40.0 {
                let w = g.size().x;
                ui.painter().galley(pos2(ax, hr.top() + 12.0), g, pal.dim);
                ax += w + 10.0;
            }
        }
        if !file && (m.unsubscribe.is_some() || m.unsub_mailto.is_some()) {
            // right after the address, underlined like Gmail's
            let g = crate::bidi::no_wrap(ui.painter(), "Unsubscribe", font(12.0), pal.dim);
            let r = Rect::from_min_size(pos2(ax, hr.top() + 12.0), g.size());
            if r.right() < end {
                let resp = ui.interact(r.expand(3.0), Id::new(("unsub", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let c = if resp.hovered() { pal.text } else { pal.dim };
                ui.painter().galley(r.min, g, c);
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, c));
                if resp.clicked() {
                    let who = if m.from.name.is_empty() { m.from.email.clone() } else { m.from.name.clone() };
                    let http = m.unsubscribe.clone().filter(|u| u.starts_with("http"));
                    self.popup = Some(Popup::Unsubscribe { who, acct: self.me(), http, mailto: m.unsub_mailto.clone(), one_click: m.one_click });
                }
            }
        }
        // "to me", with the details on a click
        let mut to: Vec<String> = m.to.iter().chain(m.cc.iter()).map(|a| if a.email.eq_ignore_ascii_case(&me) { "me".to_string() } else { short_name(&a.name, &a.email) }).collect();
        if !m.bcc.is_empty() {
            to.push(format!("bcc: {}", m.bcc.iter().map(|a| if a.email.eq_ignore_ascii_case(&me) { "me".to_string() } else { short_name(&a.name, &a.email) }).collect::<Vec<_>>().join(", ")));
        }
        let text = format!("to {}", if to.is_empty() { "undisclosed recipients".into() } else { to.join(", ") });
        let g = crate::bidi::truncated(ui.painter(), text, font(12.0), pal.dim, (hr.right() - 60.0 - nx).max(40.0));
        let tr = Rect::from_min_size(pos2(nx, hr.top() + 31.0), g.size() + vec2(18.0, 0.0));
        ui.painter().galley(tr.min, g, pal.dim);
        let details = ui.interact(tr, Id::new(("to", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        crate::widgets::triangle(ui.painter(), pos2(tr.right() - 7.0, tr.center().y + 1.0), if details.hovered() { pal.text } else { pal.dim });
        let room = egui::Frame::NONE.inner_margin(egui::Margin { left: 6, right: 14, top: 4, bottom: 4 });
        egui::Popup::from_toggle_button_response(&details.tip("Show details")).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| room.show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.spacing_mut().item_spacing = vec2(10.0, 7.0);
            let list = |v: &Vec<Address>| v.iter().map(|a| a.full()).collect::<Vec<_>>().join("\n");
            let safe = match m.encrypted {
                Some(true) => "Standard encryption (TLS)".to_string(),
                Some(false) => format!("{} did not encrypt this message", if m.mailed_by.is_empty() { "The sender" } else { &m.mailed_by }),
                None => String::new(),
            };
            let rows = [
                ("from:", m.from.full()),
                ("reply-to:", list(&m.reply_to)),
                ("to:", list(&m.to)),
                ("cc:", list(&m.cc)),
                ("bcc:", list(&m.bcc)),
                ("date:", exact(m.date)),
                ("subject:", m.subject.clone()),
                ("mailed-by:", m.mailed_by.clone()),
                ("signed-by:", m.signed_by.clone()),
                ("security:", safe),
            ];
            for (k, v) in rows.into_iter().filter(|r| !r.1.is_empty()) {
                ui.horizontal_top(|ui| {
                    let g = ui.painter().layout_no_wrap(k.to_string(), font(12.0), pal.faint);
                    let (r, _) = ui.allocate_exact_size(vec2(62.0, g.size().y), Sense::hover());
                    ui.painter().galley(pos2(r.right() - g.size().x, r.top()), g, pal.faint);
                    let open = k == "security:" && m.encrypted == Some(false);
                    if k == "security:" {
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, r.height()), Sense::hover());
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, if open { icon::LOCK_OPEN } else { icon::LOCK }, icon_font(14.0), if open { pal.red } else { pal.dim });
                        ui.spacing_mut().item_spacing.x = 5.0;
                    }
                    let rt = RichText::new(v).size(12.0).color(if open { pal.red } else { pal.text });
                    let text = if k == "subject:" { crate::bidi::wt(ui, rt) } else { crate::bidi::wt_ltr(ui, rt) };
                    ui.add(egui::Label::new(text).wrap());
                });
            }
            if self.always_from(m) {
                ui.horizontal(|ui| {
                    let g = ui.painter().layout_no_wrap("images:".into(), font(12.0), pal.faint);
                    let (r, _) = ui.allocate_exact_size(vec2(62.0, g.size().y), Sense::hover());
                    ui.painter().galley(pos2(r.right() - g.size().x, r.top()), g, pal.faint);
                    ui.label(RichText::new("always displayed from this sender").size(12.0).color(pal.text));
                    if ui.add(egui::Button::new(RichText::new("Don't display from now on").size(12.0).color(pal.link)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.acts.push(Act::ImagesFrom(m.from.email.clone(), false));
                    }
                });
            }
        }));
    }

    /// A person's card: write to them, copy the address, find their mail.
    fn person_card(&mut self, resp: &egui::Response, name: &str, email: &str, pic: &str) {
        let pal = self.pal;
        egui::Popup::from_toggle_button_response(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
            ui.set_min_width(300.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                avatar(ui, &mut self.images, r, name, email, pic);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(crate::bidi::wt(ui, RichText::new(name).font(bold(16.0)).color(pal.text)));
                    ui.label(crate::bidi::wt_ltr(ui, RichText::new(email).color(pal.dim)));
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.menu_btn(crate::bidi::wt(ui, format!("{}  Send email", icon::MAIL))) {
                    self.acts.push(Act::Link(format!("mailto:{email}")));
                }
                if ui.menu_btn(crate::bidi::wt(ui, format!("{}  Copy address", icon::COPY))) {
                    ui.ctx().copy_text(email.to_string());
                    self.acts.push(Act::Toast(format!("Copied {email}.")));
                }
                if ui.menu_btn(crate::bidi::wt(ui, format!("{}  Their emails", icon::SEARCH))) {
                    self.acts.push(Act::Search(format!("from:{email}")));
                }
            });
        });
    }

    /// The ⋮ menu of a message.
    fn message_menu(&mut self, more: &egui::Response, m: &Message) {
        let me = self.me();
        let mine = m.from.email.eq_ignore_ascii_case(&me);
        let pal = self.pal;
        // (one that's still on its way: Gmail doesn't have it yet)
        let out = m.id.starts_with("out:");
        egui::Popup::menu(more).show(|ui| {
            crate::widgets::menu_rows(ui, 250.0);
            let row = |ui: &mut egui::Ui, ic: &str, text: &str| crate::widgets::menu_item(ui, &pal, ic, text);
            if row(ui, icon::REPLY, "Reply") {
                self.acts.push(Act::Reply(m.id.clone(), Kind::Reply));
            }
            if self.many(m) && row(ui, icon::REPLY_ALL, "Reply to all") {
                self.acts.push(Act::Reply(m.id.clone(), Kind::ReplyAll));
            }
            if row(ui, icon::FORWARD, "Forward") {
                self.acts.push(Act::Reply(m.id.clone(), Kind::Forward));
            }
            if self.can_react(m) && row(ui, icon::SMILE, "Add reaction") {
                self.react_to = Some(m.id.clone());
            }
            crate::widgets::menu_line(ui);
            if out {
                if row(ui, icon::PRINT, "Print") {
                    self.acts.push(Act::PrintMessage(m.id.clone()));
                }
                return;
            }
            if m.has(TRASH) {
                if row(ui, icon::INBOX, "Restore this message") {
                    self.acts.push(Act::TrashMessage { msg: m.id.clone(), undo: true });
                }
            } else if row(ui, icon::DELETE, "Delete this message") {
                self.acts.push(Act::TrashMessage { msg: m.id.clone(), undo: false });
            }
            if row(ui, icon::UNREAD, "Mark unread from here") {
                self.acts.push(Act::UnreadFrom(m.id.clone()));
            }
            crate::widgets::menu_line(ui);
            if !mine {
                let who = if m.from.name.is_empty() { &m.from.email } else { &m.from.name };
                if self.local.is_blocked(&me, &m.from.email) {
                    if row(ui, icon::BLOCK, &format!("Unblock \"{who}\"")) {
                        self.acts.push(Act::Block { acct: me.clone(), email: m.from.email.clone(), on: false });
                    }
                } else if row(ui, icon::BLOCK, &format!("Block \"{who}\"")) {
                    self.popup = Some(Popup::Confirm { title: "Block this email address", text: format!("Future messages from \"{who}\" ({}) will be marked as spam.", m.from.email), ok: "Block".into(), act: Act::Block { acct: me.clone(), email: m.from.email.clone(), on: true } });
                }
                if !m.has(SPAM) && row(ui, icon::SPAM, "Report spam") {
                    self.acts.push(Act::spam(vec![m.thread_id.clone()]));
                }
            }
            if row(ui, icon::FILTER, "Filter messages like this") {
                self.popup = Some(Popup::Filter(Box::new(crate::more::FilterForm { acct: me.clone(), c: crate::find::Criteria { from: m.from.email.clone(), ..Default::default() }, ..Default::default() })));
            }
            if row(ui, icon::SEARCH, &format!("Find emails from {}", if m.from.name.is_empty() { &m.from.email } else { &m.from.name })) {
                self.acts.push(Act::Search(format!("from:{}", m.from.email)));
            }
            crate::widgets::menu_line(ui);
            if row(ui, icon::PRINT, "Print") {
                self.acts.push(Act::PrintMessage(m.id.clone()));
            }
            if row(ui, icon::DOWNLOAD, "Download message") {
                self.acts.push(Act::DownloadEml(m.id.clone()));
            }
            if row(ui, icon::CODE, "Show original") {
                self.acts.push(Act::ShowOriginal(m.id.clone()));
            }
        });
    }

    /// What's under the first two lines of an open message.
    fn content_ui(&mut self, ui: &mut egui::Ui, m: &Message) {
        let pal = self.pal;
        ui.add_space(6.0);
        if let Some((text, true)) = self.out_state(&m.id) {
            ui.horizontal(|ui| {
                ui.add_space(LEFT);
                Frame::new().fill(crate::theme::mix(pal.panel, pal.red, 0.12)).corner_radius(8.0).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::bidi::wt(ui, RichText::new(text).color(pal.text)));
                        if ui.add(egui::Button::new(RichText::new("Outbox").color(pal.link).strong()).frame(false)).clicked() {
                            self.acts.push(Act::Outbox);
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        if m.has(SPAM) && !m.has(TRASH) {
            ui.horizontal(|ui| {
                ui.add_space(LEFT);
                Frame::new().fill(crate::theme::mix(pal.panel, pal.red, 0.12)).corner_radius(8.0).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::bidi::wt(ui, RichText::new(format!("{}  This message is in Spam.", icon::SPAM)).color(pal.text)));
                        if ui.add(egui::Button::new(RichText::new("Report not spam").color(pal.link)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.not_spam(vec![m.thread_id.clone()]);
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        if m.has(TRASH) && self.bin() != Some(true) {
            ui.horizontal(|ui| {
                ui.add_space(LEFT);
                Frame::new().fill(pal.chip).corner_radius(8.0).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::bidi::wt(ui, RichText::new(format!("{}  This message is in the trash.", icon::DELETE)).color(pal.text)));
                        if ui.add(egui::Button::new(RichText::new("Restore message").color(pal.link)).frame(false)).clicked() {
                            self.acts.push(Act::TrashMessage { msg: m.id.clone(), undo: true });
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        if !m.has(DRAFT) {
            self.blocked_ui(ui, m);
            // a sign-in or verification code: copy it without hunting for it
            self.compile(m);
            if let Some(code) = self.bodies.get(&m.id).and_then(|b| b.code.clone()).filter(|_| !m.has(SENT)) {
                ui.horizontal(|ui| {
                    ui.add_space(LEFT);
                    if outline(ui, &format!("Copy code {code}"), Some(icon::COPY), pal.line, pal.text).tip("Puts the code on the clipboard").clicked() {
                        ui.ctx().copy_text(code.clone());
                        self.toast(format!("Code {code} copied."), None);
                    }
                });
                ui.add_space(10.0);
            }
        }
        self.body_ui(ui, m, LEFT, RIGHT);
        self.attachments_ui(ui, m);
        self.reactions_ui(ui, m);
    }

    fn star_message(&mut self, thread: &str, msg: &str, on: bool) {
        let me = self.me();
        self.label_message(&me, thread, &[msg.to_string()], if on { Change::Star } else { Change::Unstar });
    }

    /// Whether a message's pictures from the web are shown (loading them tells the sender that
    /// it's read, so what's in Spam always asks).
    pub(crate) fn shows_pictures(&self, m: &Message) -> bool {
        self.allow_images.contains(&m.id) || !m.has(SPAM) && (self.s.images || self.always_from(m))
    }

    /// "Always display images from ..." was chosen for its sender.
    fn always_from(&self, m: &Message) -> bool {
        self.s.images_from.iter().any(|e| m.from.email.eq_ignore_ascii_case(e))
    }

    /// Gets a message's text ready to be shown, once.
    fn compile(&mut self, m: &Message) {
        if !self.bodies.contains_key(&m.id) {
            // (the mail shown under an answer that's being written was unfolded there already)
            let sort = (!m.id.starts_with("quote:")).then(|| crate::folds::of(m));
            let (blocks, remote) = match (&m.html, &m.text) {
                (Some(h), _) => {
                    let doc = crate::html::parse(h);
                    let mut c = Compiler::new(&doc.css, sort);
                    let b = c.compile(&doc.root);
                    (b, c.remote_images)
                }
                (None, Some(t)) => (crate::render::plain(t, sort), false),
                _ => (vec![], false),
            };
            if self.bodies.len() > 60 {
                // forget those of conversations that aren't open
                let keep: Vec<String> = self.shown.iter().flat_map(|s| s.1.messages.iter()).map(|m| m.id.clone()).collect();
                self.bodies.retain(|k, _| keep.contains(k));
            }
            let head: String = m.text.as_deref().unwrap_or("").chars().take(600).collect();
            let code = crate::codes::find(&m.subject, &format!("{}\n{head}", m.snippet));
            let mut body = Body::new(blocks, remote);
            body.code = code;
            self.bodies.insert(m.id.clone(), body);
        }
    }

    /// A message's text, with `left` and `right` free at its sides.
    pub fn body_ui(&mut self, ui: &mut egui::Ui, m: &Message, left: f32, right: f32) {
        let pal = self.pal;
        self.compile(m);
        let Some(mut body) = self.bodies.remove(&m.id) else { return };
        let remote = body.remote;
        let show_images = self.shows_pictures(m);
        if remote && !show_images {
            ui.horizontal(|ui| {
                ui.add_space(left);
                Frame::new().fill(pal.chip).corner_radius(4.0).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new("Images are not displayed.").color(pal.text));
                        let link = |ui: &mut egui::Ui, text: &str| ui.add(egui::Button::new(crate::bidi::wt(ui, RichText::new(text).color(pal.link))).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                        if link(ui, "Display images below") {
                            self.acts.push(Act::AllowImages(m.id.clone()));
                        }
                        if !m.has(SPAM) && !m.from.email.is_empty() && !m.id.starts_with("eml:") {
                            ui.label(RichText::new("-").color(pal.dim));
                            if link(ui, &format!("Always display images from {}", m.from.email)) {
                                self.acts.push(Act::ImagesFrom(m.from.email.clone(), true));
                            }
                        }
                    });
                });
            });
            ui.add_space(6.0);
        }
        // inline pictures (cid:) from the message's parts
        let mut cid_keys: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for a in m.attachments.iter().filter(|a| a.content_id.is_some()) {
            let key = format!("cid:{}:{}", m.id, a.content_id.as_deref().unwrap_or(""));
            cid_keys.insert(a.content_id.clone().unwrap_or_default(), key.clone());
            if !self.images.known(&key) {
                if let Some(d) = &a.data {
                    self.images.provide(&key, d.clone());
                } else if !a.id.is_empty() {
                    self.images.pending(&key);
                    let (mid, aid) = (m.id.clone(), a.id.clone());
                    self.fetch_bytes(&mid, &aid, key, crate::mail::Purpose::Inline);
                }
            }
        }
        let lookup = move |cid: &str| cid_keys.get(cid).cloned();
        let page_bg = pal.panel;
        let body_w = (ui.available_width() - left - right).max(100.0);
        let mut clicked = None;
        ui.horizontal_top(|ui| {
            ui.add_space(left);
            ui.allocate_ui_with_layout(vec2(body_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(body_w);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let mut v = View {
                    images: &mut self.images,
                    show_images,
                    dark: pal.dark,
                    text: pal.text,
                    // (Gmail has a blue of its own for the mails)
                    link: if pal.link == hex(0x0b57d0) { crate::render::LINK } else { pal.link },
                    page_bg,
                    cid: &lookup,
                    clicked: None,
                    hovered: None,
                    salt: Id::new(("body", &m.id)),
                };
                v.show(ui, &mut body);
                clicked = v.clicked.take();
                if let Some(h) = v.hovered.take() {
                    self.hover_link = Some(h);
                }
            });
        });
        self.bodies.insert(m.id.clone(), body);
        if let Some(l) = clicked {
            self.acts.push(Act::Link(l));
        }
    }

    /// The bytes of a picture attachment for its tile, fetched when it's shown.
    fn picture_key(&mut self, m: &Message, idx: usize, a: &Attachment) -> String {
        let key = format!("att:{}:{}", m.id, idx);
        if !self.images.known(&key) && a.size < 15 * 1024 * 1024 {
            if let Some(d) = &a.data {
                self.images.provide(&key, d.clone());
            } else if !a.id.is_empty() {
                self.images.pending(&key);
                self.fetch_bytes(&m.id, &a.id, key.clone(), crate::mail::Purpose::Inline);
            }
        }
        key
    }

    pub(crate) fn attachments_ui(&mut self, ui: &mut egui::Ui, m: &Message) {
        let pal = self.pal;
        let all: Vec<(usize, &Attachment)> = m.attachments.iter().enumerate().filter(|(_, a)| !a.inline).collect();
        if all.is_empty() {
            return;
        }
        ui.add_space(20.0);
        let (left, right) = (ui.cursor().left() + LEFT, ui.max_rect().right() - RIGHT);
        let y = ui.cursor().top();
        let dots = crate::theme::mix(pal.panel, pal.faint, 0.6);
        ui.painter().add(egui::Shape::Vec(egui::Shape::dashed_line(&[pos2(left, y), pos2(right, y)], Stroke::new(1.0, dots), 1.0, 2.0)));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(LEFT);
            ui.set_height(28.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            let n = all.len();
            ui.label(RichText::new(if n == 1 { "One attachment".to_string() } else { format!("{n} attachments") }).font(bold(14.0)).color(pal.text));
            if !m.id.starts_with("out:") && !m.id.starts_with("eml:") {
                ui.label(RichText::new("•  Scanned by Gmail").font(font(14.0)).color(pal.text));
                ui.label(RichText::new(icon::INFO).font(icon_font(13.0)).color(pal.dim)).tip("Gmail checks attachments for viruses before it delivers a message.");
            }
            if n > 1 {
                let r = Rect::from_center_size(pos2(right - 14.0, ui.max_rect().center().y), vec2(34.0, 34.0));
                if icon_at(ui, r, Id::new(("all", &m.id)), icon::DOWNLOAD, "Download all attachments", 15.0, pal.dim, pal.hover).clicked() {
                    self.acts.push(Act::DownloadAll(m.id.clone()));
                }
            }
        });
        ui.add_space(8.0);
        // (calendar files get a line instead of a tile: what's in them is shown as an event)
        let (lines, tiles): (Vec<_>, Vec<_>) = all.into_iter().partition(|x| x.1.is_calendar());
        if !tiles.is_empty() {
            text_row(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
                for (idx, a) in tiles {
                    self.tile_ui(ui, m, idx, a);
                }
            });
        }
        for (idx, a) in lines {
            ui.horizontal(|ui| {
                ui.add_space(LEFT);
                ui.set_height(28.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(RichText::new(icon::FILE).font(icon_font(14.0)).color(badge(&a.filename).0));
                ui.label(crate::bidi::wt(ui, RichText::new(if a.filename.is_empty() { "invite.ics" } else { &a.filename }).font(font(14.0)).color(pal.text)));
                if ui.add(egui::Button::new(RichText::new("Download").font(font(14.0)).color(pal.link)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.acts.push(Act::Download { msg: m.id.clone(), att: idx, open: false });
                }
            });
        }
    }

    /// An attachment as a tile: a picture of it, or its kind, with its name underneath.
    fn tile_ui(&mut self, ui: &mut egui::Ui, m: &Message, idx: usize, a: &Attachment) {
        let pal = self.pal;
        let (r, resp) = ui.allocate_exact_size(vec2(180.0, 120.0), Sense::click());
        let round = CornerRadius::same(8);
        ui.painter().rect_filled(r, round, pal.hover);
        let (color, ext) = badge(&a.filename);
        let kind = crate::viewer::kind(&a.mime, &a.filename);
        let picture = kind == Some(crate::viewer::Kind::Picture) || a.mime.starts_with("image/");
        let key = picture.then(|| self.picture_key(m, idx, a));
        let drew = match key.and_then(|k| self.images.get(&k)) {
            Some((t, s)) => {
                // it fills the tile, cut to its shape
                let k = (r.width() / s.x).max(r.height() / s.y);
                let part = r.size() / (s * k);
                let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
                egui::Image::new((t.id(), r.size())).uv(uv).corner_radius(round).paint_at(ui, r);
                true
            }
            None => false,
        };
        let strip = Rect::from_min_max(pos2(r.left(), r.bottom() - 36.0), r.max);
        // (not `hovered()`: the buttons on the tile take that away, and it would flicker)
        let over = resp.contains_pointer();
        if !drew {
            let b = Rect::from_center_size(pos2(r.center().x, r.top() + 42.0), vec2(40.0, 40.0));
            ui.painter().rect_filled(b, CornerRadius::same(6), color);
            let mail = kind == Some(crate::viewer::Kind::Mail);
            crate::bidi::text(ui.painter(), b.center(), Align2::CENTER_CENTER, if mail { icon::MAIL } else { &ext }, if mail { icon_font(17.0) } else { bold(11.0) }, Color32::WHITE);
            // (under the mouse the name and the size are at the top: not twice)
            if !over {
                ui.painter().rect_filled(strip, CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, if pal.dark { pal.chip } else { pal.panel });
                let g = crate::bidi::truncated(ui.painter(), &a.filename, bold(12.0), pal.text, 160.0);
                ui.painter().galley(pos2(strip.left() + 10.0, strip.top() + 3.0), g, pal.text);
                crate::bidi::text(ui.painter(), pos2(strip.left() + 10.0, strip.bottom() - 9.0), Align2::LEFT_CENTER, human_size(a.size), font(11.0), pal.dim);
            }
        }
        ui.painter().rect_stroke(r, round, Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
        if over {
            ui.painter().rect_filled(r, round, Color32::from_rgba_unmultiplied(32, 33, 36, if drew { 200 } else { 225 }));
            let g = crate::bidi::galley(ui.painter(), &a.filename, bold(12.0), Color32::WHITE, 156.0, 2);
            let h = g.size().y;
            let x = crate::bidi::draw_x(&g, r.left() + 12.0, r.left() + 168.0);
            ui.painter().galley(pos2(x, r.top() + 10.0), g, Color32::WHITE);
            crate::bidi::text(ui.painter(), pos2(r.left() + 12.0, r.top() + 20.0 + h), Align2::LEFT_CENTER, human_size(a.size), font(11.0), Color32::from_white_alpha(200));
            let at = |k: f32| Rect::from_center_size(pos2(r.left() + 26.0 + k * 40.0, r.bottom() - 24.0), vec2(36.0, 36.0));
            let glow = Color32::from_white_alpha(40);
            let save = icon_at(ui, at(0.0), Id::new(("dl", &m.id, idx)), icon::DOWNLOAD, "Download", 15.0, Color32::WHITE, glow);
            let open = icon_at(ui, at(1.0), Id::new(("op", &m.id, idx)), icon::OPEN, "Open", 15.0, Color32::WHITE, glow);
            if save.clicked() || open.clicked() {
                self.acts.push(Act::Download { msg: m.id.clone(), att: idx, open: open.clicked() });
            } else if resp.clicked() {
                // (what the viewer can't show opens in its own app)
                self.acts.push(Act::Preview { msg: m.id.clone(), att: idx });
            }
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

/// Things beside each other, from where a message's text starts; so do the rows after the first.
pub fn text_row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let room = Margin { left: LEFT as i8, right: RIGHT as i8, ..Margin::ZERO };
    Frame::NONE.inner_margin(room).show(ui, |ui| ui.horizontal_wrapped(add).inner).inner
}

/// "3 older messages": two lines with their number on them.
fn folded_line(ui: &mut egui::Ui, n: usize, pal: &crate::theme::Pal) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let line = crate::theme::mix(pal.panel, pal.line, 0.8);
    for y in [-4.0, 0.0, 4.0] {
        ui.painter().hline(r.x_range(), r.center().y + y, Stroke::new(1.0, line));
    }
    let c = pos2(r.left() + 36.0, r.center().y);
    ui.painter().circle(c, 14.0, if resp.hovered() { pal.hover } else { pal.panel }, Stroke::new(1.0, pal.line));
    crate::bidi::text(ui.painter(), c, Align2::CENTER_CENTER, n.to_string(), font(12.0), pal.dim);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
