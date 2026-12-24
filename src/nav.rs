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
            let more_row = self.nav_row(ui, if more { icon::UP } else { icon::DOWN }, if more { "Less" } else { "More" }, false, 0, false, None);
            if more_row.clicked() {
                self.nav_more = !more;
            }
            // dragging mail over "More" opens it, to reach Spam and Trash
            if self.dragging.is_some() && ui.rect_contains_pointer(more_row.rect) {
                self.nav_more = true;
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
            // hidden labels are under "More", like Gmail's
            let more_open = self.nav_more;
            let mut user: Vec<Label> = labels.iter().filter(|l| !l.system && (l.list_visibility != "labelHide" || more_open)).cloned().collect();
            user.sort_by_key(|l| l.name.to_lowercase());
            for l in user {
                if l.list_visibility == "labelShowIfUnread" && l.threads_unread == 0 && !more_open {
                    continue;
                }
                let depth = l.name.matches('/').count();
                let short = l.name.rsplit('/').next().unwrap_or(&l.name).to_string();
                let (bg, _) = label_colors(&l, &pal);
                let color = if l.color.is_some() { bg } else { pal.dim };
                let on = self.folder == Folder::Label(l.id.clone());
                let r = self.nav_row(ui, icon::LABEL, &short, on, l.threads_unread, true, Some((color, depth)));
                self.drop_target(ui, r.rect, &Folder::Label(l.id.clone()), &l.name);
                if r.clicked() {
                    self.acts.push(Act::Go(Folder::Label(l.id.clone())));
                }
                self.label_menu(&r, &l);
                let hidden = l.list_visibility == "labelHide" || l.list_visibility == "labelShowIfUnread" && l.threads_unread == 0;
                r.tip(if hidden { format!("{}\nHidden from the list (right-click to show it)", l.name) } else { l.name.clone() });
            }
            ui.add_space(16.0);
        });
    }

    /// Right-click on a label: color, rename, list visibility, sublabel, delete.
    fn label_menu(&mut self, r: &egui::Response, l: &Label) {
        let pal = self.pal;
        r.context_menu(|ui| {
            ui.set_min_width(210.0);
            ui.menu_button("Label color", |ui| {
                egui::Grid::new(("label_colors", &l.id)).spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                    for (k, (bg, fg)) in LABEL_COLORS.iter().enumerate() {
                        let (sr, sresp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        let c = crate::render::parse_color(bg).unwrap_or(pal.chip);
                        ui.painter().rect_filled(sr.shrink(2.0), CornerRadius::same(5), c);
                        if sresp.hovered() {
                            ui.painter().rect_stroke(sr, CornerRadius::same(6), egui::Stroke::new(1.5, pal.text), egui::StrokeKind::Inside);
                        }
                        if l.color.as_ref().is_some_and(|x| x.0.eq_ignore_ascii_case(bg)) {
                            let f = crate::render::parse_color(fg).unwrap_or(Color32::WHITE);
                            crate::bidi::text(ui.painter(), sr.center(), Align2::CENTER_CENTER, icon::CHECK, icon_font(11.0), f);
                        }
                        if sresp.clicked() {
                            self.acts.push(Act::EditLabel { id: l.id.clone(), name: None, color: Some((bg.to_string(), fg.to_string())), show: None });
                            ui.close();
                        }
                        if k % 8 == 7 {
                            ui.end_row();
                        }
                    }
                });
            });
            if ui.button("Edit").clicked() {
                self.popup = Some(Popup::EditLabel { id: l.id.clone(), name: l.name.clone() });
            }
            ui.menu_button("In the label list", |ui| {
                for (v, txt) in [("labelShow", "Show"), ("labelShowIfUnread", "Show if unread"), ("labelHide", "Hide (it moves under More)")] {
                    if ui.radio(l.list_visibility == v, txt).clicked() {
                        self.acts.push(Act::EditLabel { id: l.id.clone(), name: None, color: None, show: Some(v.to_string()) });
                        ui.close();
                    }
                }
            });
            if ui.button("Add sublabel").clicked() {
                self.popup = Some(Popup::NewLabel { name: format!("{}/", l.name), apply: vec![] });
            }
            ui.separator();
            if ui.button(crate::bidi::wt(ui, format!("Remove label \"{}\"", l.name.rsplit('/').next().unwrap_or(&l.name)))).clicked() {
                self.popup = Some(Popup::Confirm { text: format!("Delete the label \"{}\"? Its conversations stay in your mail; they only lose this label.", l.name), ok: "Delete".into(), act: Act::DeleteLabel(l.id.clone()) });
            }
        });
    }

    fn nav_item(&mut self, ui: &mut egui::Ui, ic: &str, name: &str, f: Folder, force_on: bool, count: u32, bold_count: bool) {
        let on = force_on || self.folder == f;
        let r = self.nav_row(ui, ic, name, on, count, bold_count, None);
        self.drop_target(ui, r.rect, &f, name);
        if r.clicked() {
            self.acts.push(Act::Go(f));
        }
    }

    /// While conversations are dragged from the list: light up the folder or label under the
    /// pointer, and move them there when they're let go.
    fn drop_target(&mut self, ui: &egui::Ui, r: egui::Rect, f: &Folder, name: &str) {
        let Some(ids) = self.dragging.clone() else { return };
        let mixed = self.by_owner(&ids).len() > 1 || ids.first().is_some_and(|id| self.owner(id) != self.cur);
        let ok = match f {
            Folder::Inbox => true,
            Folder::Label(l) if [STARRED, IMPORTANT, SPAM, TRASH].contains(&l.as_str()) => true,
            // labels belong to one account
            Folder::Label(l) => !mixed && !l.starts_with("CATEGORY_") && ![SENT, DRAFT, "SCHEDULED"].contains(&l.as_str()) && self.folder != *f,
            _ => false,
        };
        if !ok || !ui.rect_contains_pointer(r) {
            return;
        }
        let pal = self.pal;
        ui.painter().rect_filled(r, CornerRadius::same(16), pal.accent.gamma_multiply(0.18));
        ui.painter().rect_stroke(r, CornerRadius::same(16), egui::Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        self.dragging = None;
        let n = ids.len();
        let what = if n == 1 { "Conversation".to_string() } else { format!("{n} conversations") };
        let home = self.folder.home_label().map(String::from);
        let in_trash = self.folder == Folder::Label(TRASH.into());
        match f {
            Folder::Label(l) if l == TRASH => self.acts.push(Act::Trash(ids)),
            _ if in_trash => self.acts.push(Act::Untrash(ids)),
            Folder::Label(l) if l == STARRED || l == IMPORTANT => {
                self.acts.push(Act::Modify { ids, add: vec![l.clone()], remove: vec![], toast: Some(if l == STARRED { format!("{what} starred.") } else { format!("{what} marked as important.") }), drop: false, undo: true });
            }
            Folder::Label(l) if l == SPAM => {
                self.acts.push(Act::Modify { ids, add: vec![SPAM.into()], remove: vec![INBOX.into()], toast: Some(format!("{what} marked as spam.")), drop: true, undo: true });
            }
            Folder::Inbox => {
                let remove: Vec<String> = home.into_iter().filter(|h| h != INBOX).chain(self.folder.eq(&Folder::Label(SPAM.into())).then(|| SPAM.to_string())).collect();
                let drop = !remove.is_empty();
                self.acts.push(Act::Modify { ids, add: vec![INBOX.into()], remove, toast: Some(format!("{what} moved to Inbox.")), drop, undo: true });
            }
            Folder::Label(l) => {
                // like "Move to": out of the folder it's in, into the label
                let remove: Vec<String> = home.into_iter().filter(|h| h != l).collect();
                let drop = !remove.is_empty();
                self.acts.push(Act::Modify { ids, add: vec![l.clone()], remove, toast: Some(format!("{what} moved to \"{name}\".")), drop, undo: true });
            }
            _ => {}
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

/// Label colors Gmail accepts (background, text): its own color menu's.
const LABEL_COLORS: [(&str, &str); 24] = [
    ("#fb4c2f", "#ffffff"), ("#ffad47", "#ffffff"), ("#fad165", "#000000"), ("#16a766", "#ffffff"), ("#43d692", "#ffffff"), ("#4a86e8", "#ffffff"), ("#a479e2", "#ffffff"), ("#f691b3", "#ffffff"),
    ("#cc3a21", "#ffffff"), ("#eaa041", "#ffffff"), ("#f2c960", "#000000"), ("#149e60", "#ffffff"), ("#3dc789", "#ffffff"), ("#3c78d8", "#ffffff"), ("#8e63ce", "#ffffff"), ("#e07798", "#ffffff"),
    ("#000000", "#ffffff"), ("#434343", "#ffffff"), ("#666666", "#ffffff"), ("#999999", "#ffffff"), ("#cccccc", "#000000"), ("#f6c5be", "#000000"), ("#c9daf8", "#000000"), ("#b9e4d0", "#000000"),
];
