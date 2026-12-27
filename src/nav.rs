//! The left column: Compose, the folders with their unread counts, categories and labels.

use crate::app::{Act, App, Popup};
use crate::bidi::Tip;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::{bold, font, icon, icon_font, label_colors};
use crate::widgets::thousands;
use egui::{Align2, Color32, CornerRadius, Id, Sense, vec2};

impl App {
    /// Only its icons are there.
    fn nav_small(&self) -> bool {
        self.s.sidebar_collapsed && !self.nav_out
    }

    pub fn nav_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let collapsed = self.nav_small();
        ui.add_space(8.0);
        // Compose
        let w = if collapsed { 56.0 } else { 140.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r.translate(vec2(0.0, 1.5)).expand(1.0), CornerRadius::same(17), Color32::from_black_alpha(30));
        }
        let (fill, color) = pal.compose_btn();
        crate::ground::bar(ui.painter(), r, 16, fill);
        crate::bidi::text(ui.painter(), egui::pos2(r.left() + 28.0, r.center().y), Align2::CENTER_CENTER, icon::PENCIL, icon_font(18.0), color);
        if !collapsed {
            crate::bidi::text(ui.painter(), egui::pos2(r.left() + 52.0, r.center().y), Align2::LEFT_CENTER, "Compose", crate::theme::medium(14.0), color);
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
            self.nav_item(ui, icon::ALL_MAIL, "All Mail", Folder::All, false, 0, false);
            self.nav_item(ui, icon::INBOX, "Inbox", Folder::Inbox, inbox_on, unread(INBOX), true);
            self.nav_item(ui, icon::STAR, "Starred", Folder::Label(STARRED.into()), false, 0, false);
            self.nav_item(ui, icon::CLOCK, "Snoozed", Folder::Label(SNOOZED.into()), false, 0, false);
            self.nav_item(ui, icon::SEND, "Sent", Folder::Label(SENT.into()), false, 0, false);
            // Gmail shows Scheduled while something is scheduled
            let me = self.me();
            if has(SCHEDULED) || self.local.scheduled.iter().any(|s| s.acct == me) || matches!(&self.folder, Folder::Label(l) if l == SCHEDULED) {
                self.nav_item(ui, icon::SCHEDULE, "Scheduled", Folder::Label(SCHEDULED.into()), false, 0, false);
            }
            self.nav_item(ui, icon::DRAFT, "Drafts", Folder::Label(DRAFT.into()), false, self.drafts_left(self.cur, total(DRAFT)), false);
            // messages that couldn't go yet (Gmail shows its Outbox at such times too)
            let waiting = self.sends.iter().filter(|s| s.waits()).count() as u32;
            if waiting > 0 && self.nav_row(ui, icon::OUTBOX, "Outbox", false, waiting, true, None).clicked() {
                self.acts.push(Act::Outbox);
            }
            // the one that's open stays in sight when the rest of them is folded
            let more = self.nav_more;
            const HIDDEN: [(&str, &str, &str); 8] = [
                (IMPORTANT, "Important", icon::IMPORTANT), (SPAM, "Spam", icon::SPAM), (TRASH, "Trash", icon::DELETE), (CAT_PERSONAL, "Primary", icon::INBOX),
                (CAT_SOCIAL, "Social", icon::PEOPLE), (CAT_UPDATES, "Updates", icon::INFO), (CAT_FORUMS, "Forums", icon::CHAT), (CAT_PROMOTIONS, "Promotions", icon::TAG),
            ];
            if let Some((id, name, ic)) = HIDDEN.iter().find(|h| !more && self.folder == Folder::Label(h.0.into())) {
                let n = if *id == IMPORTANT || *id == TRASH { 0 } else { unread(id) };
                self.nav_item(ui, ic, name, self.folder.clone(), true, n, true);
            }
            // More / Less
            let more_row = self.nav_row(ui, if more { icon::UP } else { icon::DOWN }, if more { "Less" } else { "More" }, false, 0, false, None);
            if more_row.clicked() {
                self.nav_more = !more;
                self.more_for_drag = false;
            }
            // mail held over "More" opens it, to reach Spam and Trash, until it's let go (not when
            // it only passes over it: the labels below would move away under the pointer)
            let rests = Id::new("over_more");
            if self.dragging.is_some() && !self.nav_more && ui.rect_contains_pointer(more_row.rect) {
                let t = ui.input(|i| i.time);
                let since = ui.data_mut(|d| *d.get_temp_mut_or(rests, t));
                if t - since > 0.35 {
                    (self.nav_more, self.more_for_drag) = (true, true);
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            } else {
                ui.data_mut(|d| d.remove::<f64>(rests));
                if self.dragging.is_none() && std::mem::take(&mut self.more_for_drag) {
                    self.nav_more = false;
                }
            }
            if self.nav_more {
                self.nav_item(ui, icon::IMPORTANT, "Important", Folder::Label(IMPORTANT.into()), false, 0, false);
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
                if self.nav_row(ui, icon::SETTINGS, "Manage labels", false, 0, false, None).clicked() {
                    self.acts.push(Act::ManageLabels);
                }
                if self.nav_row(ui, icon::ADD, "Create new label", false, 0, false, None).clicked() {
                    self.popup = Some(Popup::new_label("", "", vec![]));
                }
            }
            if !collapsed {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    ui.label(RichText::new("Labels").font(font(16.0)).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(12.0);
                        if crate::widgets::icon_btn(ui, icon::ADD, "Create new label", 14.0, pal.dim).clicked() {
                            self.popup = Some(Popup::new_label("", "", vec![]));
                        }
                    });
                });
            } else {
                ui.add_space(8.0);
            }
            // hidden labels are under "More", like Gmail's
            let more_open = self.nav_more;
            let open_now = self.folder.clone();
            let here = |l: &Label| open_now == Folder::Label(l.id.clone());
            let mut user: Vec<Label> = labels.iter().filter(|l| !l.system && (l.list_visibility != "labelHide" || more_open || here(l))).cloned().collect();
            user.retain(|l| l.list_visibility != "labelShowIfUnread" || l.threads_unread > 0 || more_open || here(l));
            user.sort_by_cached_key(|l| label_order(&l.name));
            let tree = label_tree(&user.iter().map(|l| l.name.as_str()).collect::<Vec<_>>());
            let me = self.me();
            let key = |l: &Label| format!("{me}/{}", l.id);
            let folded: Vec<bool> = user.iter().map(|l| self.s.folded.contains(&key(l))).collect();
            for (k, l) in user.iter().enumerate() {
                // (one label in the other, as far as it goes)
                let over: Vec<usize> = std::iter::successors(tree[k].0, |p| tree[*p].0).take(20).collect();
                if over.iter().any(|p| folded[*p]) && !here(l) {
                    continue;
                }
                let (depth, short) = (over.len(), tree[k].1.clone());
                let has_more = tree.iter().any(|t| t.0 == Some(k));
                let l = l.clone();
                let (bg, _) = label_colors(&l, &pal);
                let color = if l.color.is_some() { bg } else { pal.dim };
                let on = self.folder == Folder::Label(l.id.clone());
                let r = self.nav_row(ui, icon::LABEL, &short, on, l.threads_unread, true, Some((color, depth)));
                self.drop_target(ui, r.rect, &Folder::Label(l.id.clone()), &l.name);
                if r.clicked() {
                    self.acts.push(Act::Go(Folder::Label(l.id.clone())));
                }
                r.context_menu(|ui| self.label_menu(ui, &l));
                // the triangle of one with others in it
                if has_more && !collapsed {
                    let at = egui::Rect::from_center_size(egui::pos2(r.rect.left() + 14.0 + depth as f32 * 12.0, r.rect.center().y), vec2(24.0, 28.0));
                    let fold = ui.interact(at, Id::new(("fold", &l.id)), Sense::click());
                    let c = if fold.hovered() { pal.text } else { pal.dim };
                    if folded[k] { crate::widgets::triangle_right(ui.painter(), at.center(), c) } else { crate::widgets::triangle(ui.painter(), at.center(), c) }
                    if fold.tip(if folded[k] { "Expand" } else { "Collapse" }).clicked() {
                        let name = key(&l);
                        if folded[k] { self.s.folded.retain(|x| *x != name) } else { self.s.folded.push(name) }
                        self.s.save();
                    }
                }
                // the ⋮ at its end does the same
                let id = Id::new(("label ⋮", &l.id));
                let open = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
                if !collapsed && self.dragging.is_none() && (open || ui.rect_contains_pointer(r.rect)) {
                    let at = egui::Rect::from_center_size(egui::pos2(r.rect.right() - 20.0, r.rect.center().y), vec2(26.0, 26.0));
                    let dots = crate::widgets::icon_at(ui, at, id, icon::MORE_V, "", 13.0, pal.dim, pal.hover);
                    egui::Popup::menu(&dots).show(|ui| self.label_menu(ui, &l));
                }
                let hidden = l.list_visibility == "labelHide" || l.list_visibility == "labelShowIfUnread" && l.threads_unread == 0;
                r.tip(if hidden { format!("{}\nHidden from the list (right-click to show it)", l.name) } else { l.name.clone() });
            }
            ui.add_space(16.0);
        });
    }

    /// A label's menu: its color, where it's listed, and changing it, in Gmail's order.
    fn label_menu(&mut self, ui: &mut egui::Ui, l: &Label) {
        let pal = self.pal;
        crate::widgets::menu_rows(ui, 220.0);
        let head = |ui: &mut egui::Ui, text: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(200.0, 28.0), Sense::hover());
            crate::bidi::text(ui.painter(), egui::pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, text, font(13.0), pal.dim);
        };
        head(ui, "Label color");
        let c = 24.0;
        let (all, area) = ui.allocate_exact_size(vec2(c * 8.0 + 28.0, c * 3.0 + 4.0), Sense::hover());
        for (k, (bg, fg)) in LABEL_COLORS.iter().enumerate() {
            let sr = egui::Rect::from_min_size(all.min + vec2(14.0 + (k % 8) as f32 * c, (k / 8) as f32 * c), vec2(c, c));
            let sresp = ui.interact(sr, area.id.with(k), Sense::click());
            let color = crate::css::parse_color(bg).unwrap_or(pal.chip);
            ui.painter().rect_filled(sr.shrink(2.5), CornerRadius::same(5), color);
            if sresp.hovered() {
                ui.painter().rect_stroke(sr.shrink(0.5), CornerRadius::same(6), egui::Stroke::new(1.5, pal.text), egui::StrokeKind::Inside);
            }
            if l.color.as_ref().is_some_and(|x| x.0.eq_ignore_ascii_case(bg)) {
                let f = crate::css::parse_color(fg).unwrap_or(Color32::WHITE);
                crate::bidi::text(ui.painter(), sr.center(), Align2::CENTER_CENTER, icon::CHECK, icon_font(11.0), f);
            }
            if sresp.clicked() {
                self.acts.push(Act::EditLabel(l.id.clone(), LabelEdit::Color(bg.to_string(), fg.to_string())));
            }
        }
        crate::widgets::menu_line(ui);
        head(ui, "In label list");
        for (v, txt) in [("labelShow", "Show"), ("labelShowIfUnread", "Show if unread"), ("labelHide", "Hide")] {
            let on = l.list_visibility == v || v == "labelShow" && l.list_visibility.is_empty();
            if crate::widgets::menu_item(ui, &pal, if on { icon::CHECK } else { "" }, txt) && !on {
                self.acts.push(Act::EditLabel(l.id.clone(), LabelEdit::Show(v.to_string())));
            }
        }
        crate::widgets::menu_line(ui);
        head(ui, "In message list");
        for (v, txt) in [(true, "Show"), (false, "Hide")] {
            let on = l.not_on_rows != v;
            // (its rows are called like those above)
            let item = ui.push_id("rows", |ui| crate::widgets::menu_item(ui, &pal, if on { icon::CHECK } else { "" }, txt)).inner;
            if item && !on {
                self.acts.push(Act::EditLabel(l.id.clone(), LabelEdit::OnRows(v)));
            }
        }
        crate::widgets::menu_line(ui);
        if crate::widgets::menu_item(ui, &pal, icon::PENCIL, "Edit") {
            self.popup = self.acct().map(|a| Popup::edit_label(l, &a.labels));
        }
        if crate::widgets::menu_item(ui, &pal, icon::DELETE, "Remove label") {
            self.remove_label(l);
        }
        if crate::widgets::menu_item(ui, &pal, icon::ADD, "Add sublabel") {
            self.popup = Some(Popup::new_label("", &l.name, vec![]));
        }
    }

    /// Asks first.
    pub fn remove_label(&mut self, l: &Label) {
        self.popup = Some(Popup::Confirm { title: "", text: format!("Delete the label \"{}\"? Its conversations stay in your mail; they only lose this label.", l.name), ok: "Delete".into(), act: Act::DeleteLabel(l.id.clone()) });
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
        let what = if n == 1 { "Conversation".to_string() } else { format!("{} conversations", crate::widgets::thousands(n as u32)) };
        let home = self.folder.home_label().map(String::from);
        let in_trash = self.folder == Folder::Label(TRASH.into());
        match f {
            Folder::Label(l) if l == TRASH => self.acts.push(Act::Trash(ids)),
            _ if in_trash => self.acts.push(Act::Untrash(ids)),
            Folder::Label(l) if l == STARRED => self.acts.push(Act::Star(ids, true)),
            Folder::Label(l) if l == IMPORTANT => {
                self.acts.push(Act::important(ids, true));
            }
            Folder::Label(l) if l == SPAM => {
                self.acts.push(Act::spam(ids));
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
        let collapsed = self.nav_small();
        let w = if collapsed { 56.0 } else { 240.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
        let fill = if on { pal.here } else if resp.hovered() { pal.hover } else { Color32::TRANSPARENT };
        if collapsed {
            let c = egui::Rect::from_center_size(r.center(), vec2(56.0, 32.0));
            ui.painter().rect_filled(c, CornerRadius::same(16), fill);
        } else {
            ui.painter().rect_filled(r, CornerRadius::same(16), fill);
        }
        let fg = if on { pal.here_text } else { pal.text };
        let strong = on || count > 0 && bold_count;
        let indent = color.map_or(0.0, |(_, d)| d as f32 * 12.0);
        let ix = if collapsed { r.center().x } else { r.left() + 26.0 + 10.0 + indent };
        let icolor = color.map_or(fg, |(c, _)| c);
        // the place that's open has a filled icon, and so do labels with a color
        let glyph = if color.is_some_and(|c| c.0 != pal.dim) || on { filled(ic) } else { ic };
        crate::bidi::text(ui.painter(), egui::pos2(ix, r.center().y), Align2::CENTER_CENTER, glyph, icon_font(15.0), icolor);
        if !collapsed {
            let f = if strong { bold(14.0) } else { font(14.0) };
            let max_w = r.width() - 80.0 - indent;
            let g = crate::bidi::truncated(ui.painter(), name, f, fg, max_w);
            ui.painter().galley(egui::pos2(r.left() + 62.0 + indent, r.center().y - g.size().y / 2.0), g, fg);
            // (a label's ⋮ takes its place)
            if count > 0 && !(color.is_some() && ui.rect_contains_pointer(r)) {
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

/// An icon as it's drawn for what's selected.
fn filled(ic: &str) -> &str {
    let pairs = [
        (icon::INBOX, icon::INBOX_FILL),
        (icon::ALL_MAIL, icon::ALL_MAIL_FILL),
        (icon::PEOPLE, icon::PEOPLE_FILL),
        (icon::STAR, icon::STAR_FILL),
        (icon::CLOCK, icon::CLOCK_FILL),
        (icon::SEND, icon::SEND_FILL),
        (icon::SCHEDULE, icon::SCHEDULE_FILL),
        (icon::DRAFT, icon::DRAFT_FILL),
        (icon::IMPORTANT, icon::IMPORTANT_FILL),
        (icon::SPAM, icon::SPAM_FILL),
        (icon::DELETE, icon::DELETE_FILL),
        (icon::LABEL, icon::LABEL_FILL),
        (icon::INFO, icon::INFO_FILL),
        (icon::CHAT, icon::CHAT_FILL),
        (icon::TAG, icon::TAG_FILL),
    ];
    pairs.iter().find(|p| p.0 == ic).map_or(ic, |p| p.1)
}

/// Label colors Gmail accepts (background, text): its own color menu's.
const LABEL_COLORS: [(&str, &str); 24] = [
    ("#fb4c2f", "#ffffff"), ("#ffad47", "#ffffff"), ("#fad165", "#000000"), ("#16a766", "#ffffff"), ("#43d692", "#ffffff"), ("#4a86e8", "#ffffff"), ("#a479e2", "#ffffff"), ("#f691b3", "#ffffff"),
    ("#cc3a21", "#ffffff"), ("#eaa041", "#ffffff"), ("#f2c960", "#000000"), ("#149e60", "#ffffff"), ("#3dc789", "#ffffff"), ("#3c78d8", "#ffffff"), ("#8e63ce", "#ffffff"), ("#e07798", "#ffffff"),
    ("#000000", "#ffffff"), ("#434343", "#ffffff"), ("#666666", "#ffffff"), ("#999999", "#ffffff"), ("#cccccc", "#000000"), ("#f6c5be", "#000000"), ("#c9daf8", "#000000"), ("#b9e4d0", "#000000"),
];
