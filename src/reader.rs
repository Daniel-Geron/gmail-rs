//! The open conversation: subject, every message (older ones folded), attachments, and the
//! Reply / Forward buttons.

use crate::app::{Act, App};
use crate::bidi::Tip;
use crate::compose::Kind;
use crate::model::*;
use crate::layout::{Body, View};
use crate::render::Compiler;
use crate::theme::{bold, font, hex, icon, icon_font, label_colors};
use crate::widgets::{avatar, icon_btn, outline, thousands};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, pos2, vec2};

impl App {
    pub fn reader_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(open) = self.open.clone() else { return };
        // toolbar
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(12.0);
            if icon_btn(ui, icon::BACK, "Back to list", 15.0, pal.dim).clicked() {
                self.acts.push(Act::CloseThread);
            }
            ui.add_space(8.0);
            self.bulk_actions(ui, vec![open.clone()]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                let ids = self.thread_ids_in_view();
                let pos = ids.iter().position(|x| *x == open);
                let (page, size, est) = self.list().map_or((0, 50, 0), |l| (l.page, self.s.page_size as usize, l.est));
                let older = pos.is_some_and(|p| p + 1 < ids.len());
                let newer = pos.is_some_and(|p| p > 0);
                if icon_btn(ui, icon::RIGHT, "Older", 12.0, if older { pal.dim } else { pal.line }).clicked() && older {
                    self.acts.push(Act::Neighbor(1));
                }
                if icon_btn(ui, icon::LEFT, "Newer", 12.0, if newer { pal.dim } else { pal.line }).clicked() && newer {
                    self.acts.push(Act::Neighbor(-1));
                }
                if let Some(p) = pos {
                    ui.label(crate::bidi::wt(ui, RichText::new(format!("{} of {}", thousands((page * size + p + 1) as u32), thousands(est.max(ids.len() as u32)))).size(12.0).color(pal.dim)));
                }
                // open or fold every message (Gmail's ; and :)
                let msgs: Vec<String> = self.acct().and_then(|a| a.threads.get(&open)).map(|t| t.messages.iter().map(|m| m.id.clone()).collect()).unwrap_or_default();
                if msgs.len() > 1 {
                    ui.add_space(10.0);
                    let all_open = msgs.iter().all(|m| self.expanded.contains(m));
                    let tip = if all_open { "Collapse all (:)" } else { "Expand all (;)" };
                    let resp = icon_btn(ui, "", tip, 15.0, pal.dim);
                    // Gmail's unfold / fold icon: two chevrons pointing apart (expand) or together (collapse)
                    let c = resp.rect.center();
                    for s in [-1.0f32, 1.0] {
                        let (tip_y, arm_y) = if all_open { (s * 2.5, s * 7.0) } else { (s * 7.0, s * 2.5) };
                        let pts = vec![egui::pos2(c.x - 5.0, c.y + arm_y), egui::pos2(c.x, c.y + tip_y), egui::pos2(c.x + 5.0, c.y + arm_y)];
                        ui.painter().line(pts, egui::Stroke::new(1.6, pal.dim));
                    }
                    if resp.clicked() {
                        self.expand_all(!all_open);
                    }
                }
            });
        });
        let Some(thread) = self.acct().and_then(|a| a.threads.get(&open)).cloned() else {
            if let Some(e) = &self.thread_error {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red))));
            } else {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(28.0).color(pal.accent)));
            }
            return;
        };
        let labels = self.acct().map(|a| a.labels.clone()).unwrap_or_default();
        egui::ScrollArea::vertical().id_salt(("reader", &open)).auto_shrink([false, false]).show(ui, |ui| {
            let by = std::mem::take(&mut self.reader_scroll);
            if by != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -by));
            }
            ui.add_space(8.0);
            // subject line with label chips
            ui.horizontal_wrapped(|ui| {
                ui.add_space(72.0);
                let subject = if thread.subject.trim().is_empty() { "(no subject)".to_string() } else { thread.subject.clone() };
                let w = ui.available_width() - 120.0;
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
                let mut shown: Vec<(String, String, Color32, Color32, bool)> = vec![];
                if tl.iter().any(|l| l == INBOX) {
                    shown.push((INBOX.into(), "Inbox".into(), pal.chip, pal.dim, true));
                }
                for l in labels.iter().filter(|l| !l.system && tl.contains(&l.id)) {
                    let (bg, fg) = label_colors(l, &pal);
                    shown.push((l.id.clone(), l.name.clone(), bg, fg, true));
                }
                for (id, name, bg, fg, removable) in shown {
                    // a Frame can't wrap by itself: move it to the next row when it won't fit
                    let cw = crate::bidi::no_wrap(ui.painter(), &name, font(12.0), fg).size().x + 30.0;
                    if ui.available_width() < cw {
                        ui.end_row();
                        ui.add_space(72.0);
                    }
                    Frame::new().fill(bg).corner_radius(4.0).inner_margin(Margin { left: 6, right: 2, top: 1, bottom: 1 }).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.label(crate::bidi::wt(ui, RichText::new(&name).size(12.0).color(fg)));
                            if removable && ui.add(egui::Button::new(RichText::new(icon::CLOSE).font(icon_font(8.0)).color(fg)).frame(false).min_size(vec2(14.0, 14.0))).tip("Remove this label").clicked() {
                                let drop = self.folder.home_label() == Some(id.as_str());
                                self.acts.push(Act::Modify { ids: vec![open.clone()], add: vec![], remove: vec![id.clone()], toast: Some(format!("The conversation has been removed from \"{name}\".")), drop, undo: true });
                            }
                        });
                    });
                }
            });
            ui.add_space(12.0);
            let n = thread.messages.len();
            // fold the middle of long conversations ("3 older messages")
            let fold = n > 4 && !self.show_all_msgs;
            let mut k = 0;
            while k < n {
                if fold && k == 1 {
                    let hidden_end = n - 2;
                    // keep expanded ones out of the fold
                    let hidden: Vec<usize> = (1..hidden_end).filter(|i| !self.expanded.contains(&thread.messages[*i].id)).collect();
                    if hidden.len() >= 2 {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                        ui.painter().hline(r.x_range(), r.center().y - 3.0, Stroke::new(1.0, pal.line));
                        ui.painter().hline(r.x_range(), r.center().y + 3.0, Stroke::new(1.0, pal.line));
                        let c = pos2(r.left() + 44.0, r.center().y);
                        ui.painter().circle(c, 14.0, pal.panel, Stroke::new(1.0, pal.line));
                        crate::bidi::text(ui.painter(), c, Align2::CENTER_CENTER, hidden.len().to_string(), font(13.0), pal.dim);
                        if resp.tip("Show all messages").clicked() {
                            self.show_all_msgs = true;
                        }
                        for i in 1..hidden_end {
                            if self.expanded.contains(&thread.messages[i].id) {
                                self.message_ui(ui, &thread.messages[i], i + 1 == n);
                            }
                        }
                        k = hidden_end;
                        continue;
                    }
                }
                self.message_ui(ui, &thread.messages[k], k + 1 == n);
                k += 1;
            }
            // reply / forward
            ui.add_space(12.0);
            let last = thread.messages.iter().rev().find(|m| !m.has(DRAFT)).cloned();
            if self.composes.iter().any(|c| c.inline) {
                self.inline_compose_ui(ui);
            } else if let Some(m) = last {
                ui.horizontal(|ui| {
                    ui.add_space(72.0);
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if outline(ui, "Reply", Some(icon::REPLY), pal.line, pal.dim).clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::Reply));
                    }
                    let many = m.to.len() + m.cc.len() > 1;
                    if many && outline(ui, "Reply all", Some(icon::REPLY_ALL), pal.line, pal.dim).clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::ReplyAll));
                    }
                    if outline(ui, "Forward", Some(icon::FORWARD), pal.line, pal.dim).clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::Forward));
                    }
                });
            }
            ui.add_space(40.0);
        });
    }

    fn message_ui(&mut self, ui: &mut egui::Ui, m: &Message, last: bool) {
        let pal = self.pal;
        let expanded = self.expanded.contains(&m.id);
        let me = self.me();
        let w = ui.available_width();
        let draft = m.has(DRAFT);
        ui.push_id(&m.id, |ui| {
            // header
            let head_h = if expanded { 52.0 } else { 56.0 };
            let (hr, hresp) = ui.allocate_exact_size(vec2(w, head_h), Sense::click());
            if self.scroll_to_msg.as_deref() == Some(m.id.as_str()) {
                self.scroll_to_msg = None;
                ui.scroll_to_rect(hr, Some(Align::TOP));
            }
            // where n / p are
            if self.msg_focus.is_some() && self.acct().and_then(|a| a.threads.get(&m.thread_id)).and_then(|t| t.messages.iter().position(|x| x.id == m.id)) == self.msg_focus {
                ui.painter().rect_filled(Rect::from_min_size(hr.left_top() + vec2(0.0, 6.0), vec2(3.0, head_h - 12.0)), 1.5, pal.accent);
            }
            let ar = Rect::from_center_size(pos2(hr.left() + 36.0, hr.top() + 26.0), vec2(40.0, 40.0));
            let pic = if m.from.email.eq_ignore_ascii_case(&me) { self.acct().map(|a| a.info.picture.clone()).unwrap_or_default() } else { String::new() };
            avatar(ui, &mut self.images, ar, &m.from.name, &m.from.email, &pic);
            let nx = hr.left() + 72.0;
            let name = if m.from.name.is_empty() { m.from.email.clone() } else { m.from.name.clone() };
            let ng = crate::bidi::no_wrap(ui.painter(), name.clone(), bold(14.0), pal.text);
            let nw = ng.size().x;
            let name_rect = Rect::from_min_size(pos2(nx, hr.top() + 8.0), ng.size());
            ui.painter().galley(name_rect.min, ng, pal.text);
            if expanded {
                // a click on the sender's name or picture: their card, to write to them, copy the
                // address or find their other mail (a click, not hover: nothing pops up by itself)
                let who = ui.interact(name_rect.union(Rect::from_center_size(ar.center(), ar.size())), Id::new(("who", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if who.hovered() {
                    ui.painter().hline(name_rect.x_range(), name_rect.bottom() - 1.0, Stroke::new(1.0, pal.text));
                }
                let (pname, pemail) = (name.clone(), m.from.email.clone());
                egui::Popup::from_toggle_button_response(&who).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
                    ui.set_min_width(300.0);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                        avatar(ui, &mut self.images, r, &pname, &pemail, &pic);
                        ui.vertical(|ui| {
                            ui.add_space(6.0);
                            ui.label(crate::bidi::wt(ui, RichText::new(&pname).font(bold(16.0)).color(pal.text)));
                            ui.label(crate::bidi::wt_ltr(ui, RichText::new(&pemail).color(pal.dim)));
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(crate::bidi::wt(ui, format!("{}  Send email", icon::MAIL))).clicked() {
                            self.acts.push(Act::Link(format!("mailto:{pemail}")));
                        }
                        if ui.button(crate::bidi::wt(ui, format!("{}  Copy address", icon::COPY))).clicked() {
                            ui.ctx().copy_text(pemail.clone());
                            self.acts.push(Act::Toast(format!("Copied {pemail}.")));
                        }
                        if ui.button(crate::bidi::wt(ui, format!("{}  Their emails", icon::SEARCH))).clicked() {
                            self.acts.push(Act::Search(format!("from:{pemail}")));
                        }
                    });
                });
            }
            let right_w = 230.0;
            if expanded {
                let addr = format!("<{}>", m.from.email);
                let max = (hr.right() - right_w - nx - nw - 10.0).max(0.0);
                let mut job = egui::text::LayoutJob::simple_singleline(addr, font(12.0), pal.dim);
                job.wrap = egui::text::TextWrapping::truncate_at_width(max);
                let g = crate::bidi::layout(ui.painter(), job);
                let addr_w = g.size().x;
                ui.painter().galley(pos2(nx + nw + 6.0, hr.top() + 10.0), g, pal.dim);
                if m.unsubscribe.is_some() || m.unsub_mailto.is_some() {
                    // right after the address, underlined like Gmail's
                    let ug = crate::bidi::no_wrap(ui.painter(), "Unsubscribe", font(12.0), pal.dim);
                    let ur = Rect::from_min_size(pos2(nx + nw + 6.0 + addr_w + 10.0, hr.top() + 10.0), ug.size());
                    if ur.right() < hr.right() - right_w {
                        let r = ui.interact(ur.expand(3.0), Id::new(("unsub", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let c = if r.hovered() { pal.text } else { pal.dim };
                        ui.painter().galley(ur.min, ug, c);
                        ui.painter().hline(ur.x_range(), ur.bottom(), Stroke::new(1.0, c));
                        if r.clicked() {
                            let who = if m.from.name.is_empty() { m.from.email.clone() } else { m.from.name.clone() };
                            let http = m.unsubscribe.clone().filter(|u| u.starts_with("http"));
                            self.popup = Some(crate::app::Popup::Unsubscribe { who, acct: self.me(), http, mailto: m.unsub_mailto.clone(), one_click: m.one_click });
                        }
                    }
                }
                // "to me" with details on hover
                let to: Vec<String> = m.to.iter().chain(m.cc.iter()).map(|a| if a.email.eq_ignore_ascii_case(&me) { "me".to_string() } else { short_name(&a.name, &a.email) }).collect();
                let to_text = format!("to {}", if to.is_empty() { "undisclosed recipients".into() } else { to.join(", ") });
                let tg = crate::bidi::no_wrap(ui.painter(), to_text, font(12.0), pal.dim);
                let tr = Rect::from_min_size(pos2(nx, hr.top() + 28.0), tg.size() + vec2(16.0, 0.0));
                ui.painter().galley(tr.min, tg, pal.dim);
                crate::bidi::text(ui.painter(), pos2(tr.right() - 6.0, tr.center().y), Align2::CENTER_CENTER, icon::DOWN, icon_font(8.0), pal.dim);
                let details = ui.interact(tr, Id::new(("to", &m.id)), Sense::click());
                let fmt_list = |v: &Vec<Address>| v.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ");
                egui::Popup::from_toggle_button_response(&details).show(|ui| {
                    ui.set_max_width(460.0);
                    egui::Grid::new("details").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                        let mut row = |k: &str, v: String| {
                            if !v.is_empty() {
                                ui.label(crate::bidi::wt(ui, RichText::new(k).color(pal.faint)));
                                let rt = RichText::new(v).color(pal.text);
                                let text = if k == "subject:" { crate::bidi::wt(ui, rt) } else { crate::bidi::wt_ltr(ui, rt) };
                                ui.add(egui::Label::new(text).wrap());
                                ui.end_row();
                            }
                        };
                        row("from:", m.from.full());
                        row("reply-to:", fmt_list(&m.reply_to));
                        row("to:", fmt_list(&m.to));
                        row("cc:", fmt_list(&m.cc));
                        row("bcc:", fmt_list(&m.bcc));
                        row("date:", local(m.date).format("%b %-d, %Y, %-I:%M %p").to_string());
                        row("subject:", m.subject.clone());
                        row("mailed-by:", m.mailed_by.clone());
                    });
                });
            } else {
                // folded: snippet on the second line
                let snip = if draft { "Draft".to_string() } else { m.snippet.clone() };
                let max = hr.right() - right_w + 100.0 - nx;
                let mut job = egui::text::LayoutJob::simple_singleline(snip, font(13.0), if draft { pal.red } else { pal.dim });
                job.wrap = egui::text::TextWrapping::truncate_at_width(max.max(10.0));
                let g = crate::bidi::layout(ui.painter(), job);
                ui.painter().galley(pos2(nx, hr.top() + 30.0), g, pal.dim);
            }
            // date, star, reply, more
            let mut x = hr.right() - 20.0;
            let cy = hr.top() + 18.0;
            if expanded {
                let more = crate::widgets::icon_at(ui, Rect::from_center_size(pos2(x, cy), vec2(32.0, 32.0)), Id::new(("more", &m.id)), icon::MORE_V, "More", 14.0, pal.dim, pal.hover);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(220.0);
                    if ui.button("Reply").clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::Reply));
                    }
                    if ui.button("Reply all").clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::ReplyAll));
                    }
                    if ui.button("Forward").clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::Forward));
                    }
                    ui.separator();
                    if ui.button("Mark unread from here").clicked() {
                        self.acts.push(Act::Modify { ids: vec![m.thread_id.clone()], add: vec![UNREAD.into()], remove: vec![], toast: None, drop: false, undo: false });
                        self.acts.push(Act::CloseThread);
                    }
                    if ui.button("Show original").clicked() {
                        self.acts.push(Act::ShowOriginal(m.id.clone()));
                    }
                    if ui.button(crate::bidi::wt(ui, format!("Find emails from {}", short_name(&m.from.name, &m.from.email)))).clicked() {
                        self.acts.push(Act::Search(format!("from:{}", m.from.email)));
                    }
                    if ui.button("Copy sender's address").clicked() {
                        ui.ctx().copy_text(m.from.email.clone());
                    }
                });
                x -= 36.0;
                if !draft {
                    let rr = Rect::from_center_size(pos2(x, cy), vec2(32.0, 32.0));
                    if crate::widgets::icon_at(ui, rr, Id::new(("reply", &m.id)), icon::REPLY, "Reply", 14.0, pal.dim, pal.hover).clicked() {
                        self.acts.push(Act::Reply(m.id.clone(), Kind::Reply));
                    }
                    x -= 36.0;
                }
            }
            let starred = m.has(STARRED);
            let sr = Rect::from_center_size(pos2(x, cy), vec2(32.0, 32.0));
            if crate::widgets::icon_at(ui, sr, Id::new(("mstar", &m.id)), if starred { icon::STAR_FILL } else { icon::STAR }, if starred { "Starred" } else { "Not starred" }, 14.0, if starred { pal.star } else { pal.dim }, pal.hover).clicked() {
                let thread_id = m.thread_id.clone();
                let msg = m.id.clone();
                self.star_message(&thread_id, &msg, !starred);
            }
            x -= 22.0;
            let d = long_date(m.date);
            let dg = crate::bidi::no_wrap(ui.painter(), d, font(12.0), pal.dim);
            ui.painter().galley(pos2(x - dg.size().x, cy - dg.size().y / 2.0), dg, pal.dim);
            if m.attachments.iter().any(|a| !a.inline) {
                crate::bidi::text(ui.painter(), pos2(x - 8.0 - crate::bidi::no_wrap(ui.painter(), long_date(m.date), font(12.0), pal.dim).size().x - 12.0, cy), Align2::CENTER_CENTER, icon::ATTACH, icon_font(12.0), pal.faint);
            }
            if hresp.clicked() && !last {
                if expanded {
                    self.expanded.remove(&m.id);
                } else {
                    self.expanded.insert(m.id.clone());
                }
            } else if hresp.clicked() && last && !expanded {
                self.expanded.insert(m.id.clone());
            }
            if !expanded {
                crate::widgets::hline(ui, crate::theme::mix(pal.panel, pal.line, 0.55));
                return;
            }
            // body
            if draft {
                ui.horizontal(|ui| {
                    ui.add_space(72.0);
                    ui.label(RichText::new("Draft").color(pal.red));
                    if ui.button("Edit").clicked() {
                        let info = self.acct().map(|a| a.info.clone()).unwrap_or_default();
                        let c = crate::compose::Compose::from_draft(self.next_id, &info, m);
                        self.next_id += 1;
                        self.composes.push(c);
                    }
                });
            }
            // a sign-in or verification code: copy it without hunting for it
            if !draft {
                let head: String = m.text.as_deref().unwrap_or("").chars().take(600).collect();
                if let Some(code) = crate::codes::find(&m.subject, &format!("{}\n{head}", m.snippet)) {
                    ui.horizontal(|ui| {
                        ui.add_space(72.0);
                        if outline(ui, &format!("Copy code {code}"), Some(icon::COPY), pal.line, pal.text).tip("Puts the code on the clipboard").clicked() {
                            ui.ctx().copy_text(code.clone());
                            self.toast(format!("Code {code} copied."), None);
                        }
                    });
                    ui.add_space(10.0);
                }
            }
            self.body_ui(ui, m);
            self.attachments_ui(ui, m);
            ui.add_space(12.0);
            if !last {
                crate::widgets::hline(ui, crate::theme::mix(pal.panel, pal.line, 0.55));
            }
        });
    }

    fn star_message(&mut self, thread: &str, msg: &str, on: bool) {
        let demo = self.demo;
        let Some(a) = self.acct_mut() else { return };
        if let Some(t) = a.threads.get_mut(thread) {
            for m in t.messages.iter_mut().filter(|m| m.id == msg) {
                if on {
                    m.labels.push(STARRED.into());
                } else {
                    m.labels.retain(|l| l != STARRED);
                }
            }
            let any = t.messages.iter().any(|m| m.has(STARRED));
            for l in a.lists.values_mut() {
                for s in l.threads.iter_mut().filter(|s| s.id == thread) {
                    if any {
                        if let Some(mm) = s.messages.iter_mut().find(|x| x.id == msg) {
                            if !mm.labels.iter().any(|x| x == STARRED) {
                                mm.labels.push(STARRED.into());
                            }
                        }
                    } else {
                        s.remove_label(STARRED);
                    }
                }
            }
        }
        if demo {
            return;
        }
        if let Some(api) = a.api.clone() {
            let email = a.info.email.clone();
            let msg = msg.to_string();
            self.hub.run(move || {
                let res = if on { api.modify_message(&msg, &[STARRED], &[]) } else { api.modify_message(&msg, &[], &[STARRED]) };
                crate::mail::Ev::Done { acct: email, what: "star".into(), res }
            });
        }
    }

    fn body_ui(&mut self, ui: &mut egui::Ui, m: &Message) {
        let pal = self.pal;
        // compile once per message
        if !self.bodies.contains_key(&m.id) {
            let (blocks, remote) = match (&m.html, &m.text) {
                (Some(h), _) => {
                    let doc = crate::html::parse(h);
                    let mut c = Compiler::new(&doc.css, true);
                    let b = c.compile(&doc.root);
                    (b, c.remote_images)
                }
                (None, Some(t)) => (crate::render::plain(t, true), false),
                _ => (vec![], false),
            };
            self.bodies.insert(m.id.clone(), Body::new(blocks, remote));
            if self.bodies.len() > 60 {
                // forget bodies of conversations not open
                let keep: Vec<String> = self.acct().and_then(|a| self.open.as_ref().and_then(|o| a.threads.get(o))).map(|t| t.messages.iter().map(|m| m.id.clone()).collect()).unwrap_or_default();
                self.bodies.retain(|k, _| keep.contains(k));
            }
        }
        let Some(mut body) = self.bodies.remove(&m.id) else { return };
        let remote = body.remote;
        let show_images = self.s.images || self.allow_images.contains(&m.id);
        if remote && !show_images {
            ui.horizontal(|ui| {
                ui.add_space(72.0);
                Frame::new().fill(pal.chip).corner_radius(4.0).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Images are not displayed.").color(pal.text));
                        if ui.add(egui::Button::new(RichText::new("Display images below").color(pal.link)).frame(false)).clicked() {
                            self.acts.push(Act::AllowImages(m.id.clone()));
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
        let body_w = ui.available_width() - 72.0 - 24.0;
        let mut clicked = None;
        ui.horizontal_top(|ui| {
            ui.add_space(72.0);
            ui.allocate_ui_with_layout(vec2(body_w.max(100.0), 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(body_w.max(100.0));
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let mut v = View {
                    images: &mut self.images,
                    show_images,
                    dark: pal.dark,
                    text: pal.text,
                    link: pal.link,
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

    fn attachments_ui(&mut self, ui: &mut egui::Ui, m: &Message) {
        let pal = self.pal;
        let atts: Vec<(usize, Attachment)> = m.attachments.iter().cloned().enumerate().filter(|(_, a)| !a.inline).collect();
        if atts.is_empty() {
            return;
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(72.0);
            let n = atts.len();
            ui.label(crate::bidi::wt(ui, RichText::new(format!("{} attachment{}", if n == 1 { "One".to_string() } else { n.to_string() }, if n == 1 { "" } else { "s" })).font(bold(14.0)).color(pal.text)));
            if n > 1 {
                ui.add_space(12.0);
                if ui.add(egui::Button::new(RichText::new(format!("{}  Download all", icon::DOWNLOAD)).color(pal.link)).frame(false)).tip("Save every attachment to your Downloads folder").clicked() {
                    self.acts.push(Act::DownloadAll(m.id.clone()));
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(72.0);
            ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
            for (idx, a) in atts {
                let (r, resp) = ui.allocate_exact_size(vec2(180.0, 120.0), Sense::click());
                ui.painter().rect_filled(r, CornerRadius::same(8), pal.hover);
                ui.painter().rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
                let is_img = a.mime.starts_with("image/");
                let mut drew = false;
                if is_img {
                    let key = format!("att:{}:{}", m.id, idx);
                    if !self.images.known(&key) && a.size < 15 * 1024 * 1024 {
                        if let Some(d) = &a.data {
                            self.images.provide(&key, d.clone());
                        } else if !a.id.is_empty() && !self.demo {
                            self.images.pending(&key);
                            let (mid, aid) = (m.id.clone(), a.id.clone());
                            self.fetch_bytes(&mid, &aid, key.clone(), crate::mail::Purpose::Inline);
                        }
                    }
                    if let Some((t, s)) = self.images.get(&key) {
                        let k = (r.width() / s.x).max((r.height() - 0.0) / s.y);
                        let size = s * k;
                        let uv_w = r.width() / size.x;
                        let uv_h = r.height() / size.y;
                        let uv = Rect::from_min_max(pos2((1.0 - uv_w) / 2.0, (1.0 - uv_h) / 2.0), pos2((1.0 + uv_w) / 2.0, (1.0 + uv_h) / 2.0));
                        egui::Image::new((t.id(), r.size())).uv(uv).corner_radius(CornerRadius::same(8)).paint_at(ui, r);
                        drew = true;
                    }
                }
                if !drew {
                    let ext = a.filename.rsplit('.').next().unwrap_or("").to_uppercase();
                    let color = match ext.as_str() {
                        "PDF" => hex(0xea4335),
                        "DOC" | "DOCX" => hex(0x4285f4),
                        "XLS" | "XLSX" | "CSV" => hex(0x34a853),
                        "PPT" | "PPTX" => hex(0xfbbc04),
                        "ZIP" | "RAR" | "7Z" => hex(0x5f6368),
                        _ => hex(0x80868b),
                    };
                    let br = Rect::from_center_size(r.center() - vec2(0.0, 14.0), vec2(40.0, 40.0));
                    ui.painter().rect_filled(br, CornerRadius::same(6), color);
                    crate::bidi::text(ui.painter(), br.center(), Align2::CENTER_CENTER, if ext.len() <= 4 { ext.as_str() } else { "FILE" }, bold(11.0), Color32::WHITE);
                }
                // name strip
                let strip = Rect::from_min_max(pos2(r.left(), r.bottom() - 36.0), r.max);
                ui.painter().rect_filled(strip, CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, if pal.dark { pal.chip } else { pal.panel });
                let mut job = egui::text::LayoutJob::simple_singleline(a.filename.clone(), font(12.0), pal.text);
                job.wrap = egui::text::TextWrapping::truncate_at_width(160.0);
                let g = crate::bidi::layout(ui.painter(), job);
                ui.painter().galley(pos2(strip.left() + 10.0, strip.top() + 4.0), g, pal.text);
                crate::bidi::text(ui.painter(), pos2(strip.left() + 10.0, strip.bottom() - 9.0), Align2::LEFT_CENTER, human_size(a.size), font(11.0), pal.faint);
                // not `hovered()`: the buttons on the card take that away, and would flicker
                if resp.contains_pointer() {
                    ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(110));
                    let d = Rect::from_center_size(r.center() + vec2(-22.0, -10.0), vec2(36.0, 36.0));
                    let o = Rect::from_center_size(r.center() + vec2(22.0, -10.0), vec2(36.0, 36.0));
                    let dl = crate::widgets::icon_at(ui, d, Id::new(("dl", &m.id, idx)), icon::DOWNLOAD, "Download", 16.0, Color32::WHITE, Color32::from_white_alpha(40));
                    let op = crate::widgets::icon_at(ui, o, Id::new(("op", &m.id, idx)), icon::OPEN, "Open", 16.0, Color32::WHITE, Color32::from_white_alpha(40));
                    if dl.clicked() {
                        self.acts.push(Act::Download { msg: m.id.clone(), att: idx, open: false });
                    } else if op.clicked() || resp.clicked() && !dl.hovered() && !op.hovered() {
                        self.acts.push(Act::Download { msg: m.id.clone(), att: idx, open: true });
                    }
                }
                resp.tip(&a.filename);
            }
        });
    }
}
