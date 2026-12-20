//! The left column: Compose, the folders with their unread counts, categories and labels.

use crate::app::{Act, App, Popup};
use crate::bidi::Tip;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::{bold, font, icon, icon_font, label_colors};
use crate::widgets::thousands;
use egui::{Align2, Color32, CornerRadius, Sense, vec2};

impl App {
    pub fn nav_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let collapsed = self.s.sidebar_collapsed;
        ui.add_space(8.0);
        // Compose
        let w = if collapsed { 56.0 } else { 140.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
        let r = r.translate(vec2(if collapsed { 0.0 } else { 0.0 }, 0.0));
        if resp.hovered() {
            ui.painter().rect_filled(r.translate(vec2(0.0, 1.5)).expand(1.0), CornerRadius::same(17), Color32::from_black_alpha(30));
        }
        ui.painter().rect_filled(r, CornerRadius::same(16), pal.compose);
        crate::bidi::text(ui.painter(), egui::pos2(r.left() + 28.0, r.center().y), Align2::CENTER_CENTER, icon::PENCIL, icon_font(18.0), pal.compose_text);
        if !collapsed {
            crate::bidi::text(ui.painter(), egui::pos2(r.left() + 52.0, r.center().y), Align2::LEFT_CENTER, "Compose", bold(14.0), pal.compose_text);
        }
        if resp.tip("Compose (c)").clicked() {
            self.acts.push(Act::ComposeNew);
        }
        ui.add_space(12.0);
        let Some(a) = self.accts.get(self.cur) else { return };
        let labels = a.labels.clone();
        let unread = |id: &str| labels.iter().find(|l| l.id == id).map_or(0, |l| l.threads_unread);
        let total = |id: &str| labels.iter().find(|l| l.id == id).map_or(0, |l| l.messages_total);
        let has = |id: &str| labels.iter().any(|l| l.id == id);
        egui::ScrollArea::vertical().id_salt("nav").auto_shrink([false, false]).show(ui, |ui| {
            let inbox_on = self.folder.is_inbox();
            if self.accts.len() > 1 {
                let n = self.inbox_unread();
                let on = self.folder.is_unified();
                self.nav_item(ui, icon::PEOPLE, "All inboxes", Folder::Unified(String::new()), on, n, true);
                ui.add_space(6.0);
            }
            // All Mail is the start folder, so it comes first
            self.nav_item(ui, icon::MAIL, "All Mail", Folder::All, false, 0, false);
            self.nav_item(ui, icon::INBOX, "Inbox", Folder::Inbox, inbox_on, unread(INBOX), true);
            self.nav_item(ui, icon::STAR, "Starred", Folder::Label(STARRED.into()), false, 0, false);
            self.nav_item(ui, icon::SEND, "Sent", Folder::Label(SENT.into()), false, 0, false);
            self.nav_item(ui, icon::DRAFT, "Drafts", Folder::Label(DRAFT.into()), false, total(DRAFT), false);
            // More / Less
            let more = self.nav_more;
            if self.nav_row(ui, if more { icon::UP } else { icon::DOWN }, if more { "Less" } else { "More" }, false, 0, false, None).clicked() {
                self.nav_more = !more;
            }
            if self.nav_more {
                self.nav_item(ui, icon::IMPORTANT, "Important", Folder::Label(IMPORTANT.into()), false, 0, false);
                if has("SCHEDULED") {
                    self.nav_item(ui, icon::SCHEDULE, "Scheduled", Folder::Label("SCHEDULED".into()), false, 0, false);
                }
                self.nav_item(ui, icon::SPAM, "Spam", Folder::Label(SPAM.into()), false, unread(SPAM), true);
                self.nav_item(ui, icon::DELETE, "Trash", Folder::Label(TRASH.into()), false, 0, false);
                let cats = self.nav_cats;
                if self.nav_row(ui, if cats { icon::UP } else { icon::TAG }, "Categories", false, 0, false, None).clicked() {
                    self.nav_cats = !cats;
                }
                if self.nav_cats {
                    for (id, name, ic) in [(CAT_SOCIAL, "Social", icon::PEOPLE), (CAT_UPDATES, "Updates", icon::INFO), (CAT_FORUMS, "Forums", icon::CHAT), (CAT_PROMOTIONS, "Promotions", icon::TAG)] {
                        self.nav_item(ui, ic, name, Folder::Label(id.into()), false, unread(id), true);
                    }
                }
                if self.nav_row(ui, icon::ADD, "Create new label", false, 0, false, None).clicked() {
                    self.popup = Some(Popup::NewLabel { name: String::new(), apply: vec![] });
                }
            }
            if !self.s.sidebar_collapsed {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    ui.label(RichText::new("Labels").font(font(16.0)).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(12.0);
                        if crate::widgets::icon_btn(ui, icon::ADD, "Create new label", 14.0, pal.dim).clicked() {
                            self.popup = Some(Popup::NewLabel { name: String::new(), apply: vec![] });
                        }
                    });
                });
            } else {
                ui.add_space(8.0);
            }
            let mut user: Vec<Label> = labels.iter().filter(|l| !l.system && l.list_visibility != "labelHide").cloned().collect();
            user.sort_by_key(|l| l.name.to_lowercase());
            for l in user {
                if l.list_visibility == "labelShowIfUnread" && l.threads_unread == 0 {
                    continue;
                }
                let depth = l.name.matches('/').count();
                let short = l.name.rsplit('/').next().unwrap_or(&l.name).to_string();
                let (bg, _) = label_colors(&l, &pal);
                let color = if l.color.is_some() { bg } else { pal.dim };
                let on = self.folder == Folder::Label(l.id.clone());
                let r = self.nav_row(ui, icon::LABEL, &short, on, l.threads_unread, true, Some((color, depth)));
                if r.clicked() {
                    self.acts.push(Act::Go(Folder::Label(l.id.clone())));
                }
                r.tip(&l.name);
            }
            ui.add_space(16.0);
        });
    }

    fn nav_item(&mut self, ui: &mut egui::Ui, ic: &str, name: &str, f: Folder, force_on: bool, count: u32, bold_count: bool) {
        let on = force_on || self.folder == f;
        let r = self.nav_row(ui, ic, name, on, count, bold_count, None);
        if r.clicked() {
            self.acts.push(Act::Go(f));
        }
    }

    /// One row: icon, name, count. `color`: a label's color and nesting depth.
    fn nav_row(&mut self, ui: &mut egui::Ui, ic: &str, name: &str, on: bool, count: u32, bold_count: bool, color: Option<(Color32, usize)>) -> egui::Response {
        let pal = self.pal;
        let collapsed = self.s.sidebar_collapsed;
        let w = if collapsed { 56.0 } else { 240.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
        let fill = if on { pal.nav_on } else if resp.hovered() { pal.hover } else { Color32::TRANSPARENT };
        if collapsed {
            let c = egui::Rect::from_center_size(r.center(), vec2(56.0, 32.0));
            ui.painter().rect_filled(c, CornerRadius::same(16), fill);
        } else {
            ui.painter().rect_filled(r, CornerRadius::same(16), fill);
        }
        let fg = if on { pal.nav_on_text } else { pal.text };
        let strong = on || count > 0 && bold_count;
        let indent = color.map_or(0.0, |(_, d)| d as f32 * 12.0);
        let ix = if collapsed { r.center().x } else { r.left() + 26.0 + 10.0 + indent };
        let icolor = color.map_or(fg, |(c, _)| c);
        let glyph = if color.is_some() && color.unwrap().0 != pal.dim { "\u{E8EC}" } else { ic };
        crate::bidi::text(ui.painter(), egui::pos2(ix, r.center().y), Align2::CENTER_CENTER, glyph, icon_font(16.0), icolor);
        if !collapsed {
            let f = if strong { bold(14.0) } else { font(14.0) };
            let max_w = r.width() - 80.0 - indent;
            let g = crate::bidi::truncated(ui.painter(), name, f, fg, max_w);
            ui.painter().galley(egui::pos2(r.left() + 62.0 + indent, r.center().y - g.size().y / 2.0), g, fg);
            if count > 0 {
                crate::bidi::text(ui.painter(), egui::pos2(r.right() - 16.0, r.center().y), Align2::RIGHT_CENTER, thousands(count), if bold_count { bold(12.0) } else { font(12.0) }, fg);
            }
        } else if count > 0 && bold_count {
            let txt = if count > 99 { "99+".to_string() } else { count.to_string() };
            let g = crate::bidi::no_wrap(ui.painter(), txt, bold(9.0), Color32::WHITE);
            let bw = (g.size().x + 6.0).max(14.0);
            let br = egui::Rect::from_min_size(egui::pos2(r.center().x + 4.0, r.top() + 1.0), vec2(bw, 14.0));
            ui.painter().rect_filled(br, CornerRadius::same(7), pal.red);
            ui.painter().galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
        }
        if collapsed { resp.tip(name) } else { resp }
    }
}

use egui::RichText;
