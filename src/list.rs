//! The conversation list: toolbar, inbox tabs and rows, as in Gmail.

use crate::app::{Act, App, Popup};
use crate::bidi::Tip;
use crate::compose::Kind;
use crate::config::Density;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::{bold, font, hex, icon, icon_font, label_colors};
use crate::widgets::{chip, icon_at, icon_btn, thousands};
use egui::{Align, Align2, Color32, CornerRadius, Id, Layout, Rect, RichText, Sense, Stroke, pos2, vec2};
use std::collections::HashMap;

const TAB_COLORS: [(&str, &str, &str, u32); 5] = [
    (CAT_PERSONAL, "Primary", icon::INBOX, 0x0b57d0),
    (CAT_PROMOTIONS, "Promotions", icon::TAG, 0x188038),
    (CAT_SOCIAL, "Social", icon::PEOPLE, 0x1a73e8),
    (CAT_UPDATES, "Updates", icon::INFO, 0xe37400),
    (CAT_FORUMS, "Forums", icon::CHAT, 0x7627bb),
];

impl App {
    pub fn list_ui(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let pal = self.pal;
        self.list_toolbar(ui, narrow);
        if self.folder.is_inbox() && self.tabs_on() && !narrow {
            self.tabs_ui(ui);
        }
        if let Some(q) = self.folder.searched().map(String::from) {
            if !narrow {
                self.search_chips(ui, &q);
            }
        }
        // "All 50 conversations on this page are selected. Select all N"
        let ids = self.thread_ids_in_view();
        if !ids.is_empty() && ids.iter().all(|id| self.selected.contains(id)) && ids.len() > 1 && !self.folder.is_unified() {
            let (est, more) = self.list().map_or((0, false), |l| (l.est, l.next.is_some()));
            ui.vertical_centered(|ui| {
                egui::Frame::new().fill(pal.hover).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if self.all_matching {
                            ui.label(crate::bidi::wt(ui, RichText::new(format!("All {} conversations are selected.", thousands(self.selected.len() as u32))).color(pal.text)));
                            if ui.add(egui::Button::new(RichText::new("Clear selection").color(pal.link)).frame(false)).clicked() {
                                self.selected.clear();
                                self.all_matching = false;
                            }
                        } else {
                            ui.label(crate::bidi::wt(ui, RichText::new(format!("All {} conversations on this page are selected.", ids.len())).color(pal.text)));
                            let label = if est as usize > ids.len() { format!("Select all {} conversations", thousands(est)) } else { "Select all conversations".to_string() };
                            if (more || est as usize > ids.len()) && ui.add(egui::Button::new(crate::bidi::wt(ui, RichText::new(label).color(pal.link))).frame(false)).clicked() {
                                self.acts.push(Act::SelectAllMatching);
                            }
                        }
                    });
                });
            });
        }
        let Some(list) = self.list().cloned() else {
            self.spinner(ui);
            return;
        };
        if list.threads.is_empty() {
            if list.loading || !list.loaded {
                self.spinner(ui);
            } else if let Some(e) = &list.error {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red))));
            } else {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    let text = match &self.folder {
                        f if f.searched().is_some() => "No messages matched your search. Try using search options such as sender, date, size and more.".to_string(),
                        Folder::Label(l) if l == SPAM => "Hooray, no spam here!".into(),
                        Folder::Label(l) if l == TRASH => "No conversations in Trash.".into(),
                        Folder::Label(l) if l == STARRED => "No starred messages. Stars let you give messages a special status to make them easier to find. To star a message, click on the star outline beside any message or conversation.".into(),
                        Folder::Inbox if !self.tabs_on() => "Your inbox is empty.".into(),
                        Folder::Tab(_) | Folder::Inbox => "Your Primary tab is empty.".into(),
                        Folder::All => "No conversations.".into(),
                        Folder::Unified(_) => "All your inboxes are empty.".into(),
                        _ => "There are no conversations with this label.".into(),
                    };
                    ui.set_max_width(520.0);
                    ui.label(crate::bidi::wt(ui, RichText::new(text).color(pal.dim)));
                });
            }
            return;
        }
        if let Some(e) = list.error.as_ref().filter(|_| self.folder.is_unified()) {
            // the others are shown; say which ones are missing
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red).size(13.0)));
            });
        }
        if self.folder.is_trash_or_spam() {
            let label = match &self.folder {
                Folder::Label(l) => l.clone(),
                _ => String::new(),
            };
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                let msg = if label == TRASH { "Messages that have been in Trash more than 30 days will be automatically deleted." } else { "Messages that have been in Spam more than 30 days will be automatically deleted." };
                ui.label(crate::bidi::wt(ui, RichText::new(msg).color(pal.dim).size(13.0)));
                if ui.add(egui::Button::new(crate::bidi::wt(ui, RichText::new(if label == TRASH { "Empty Trash now" } else { "Delete all spam messages now" }).color(pal.link).size(13.0))).frame(false)).clicked() {
                    self.popup = Some(Popup::Confirm { text: "This action will affect all conversations in this folder. Are you sure you want to continue?".into(), ok: "Delete all".into(), act: Act::EmptyFolder(label.clone()) });
                }
            });
            crate::widgets::hline(ui, pal.line);
        }
        let row_h = match self.s.density {
            Density::Default => 40.0,
            Density::Comfortable => 40.0,
            Density::Compact => 32.0,
        };
        let mut scroll = egui::ScrollArea::vertical().id_salt(("list", if self.folder.is_unified() { usize::MAX } else { self.cur }, format!("{:?}", self.folder))).auto_shrink([false, false]);
        if self.list_scroll_top {
            self.list_scroll_top = false;
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        // per account: its address and labels (the combined inbox shows several)
        let people: Vec<(String, HashMap<String, Label>)> = self.accts.iter().map(|a| (a.info.email.to_lowercase(), a.labels.iter().map(|l| (l.id.clone(), l.clone())).collect())).collect();
        let owners = self.merged_from.clone();
        let unified = self.folder.is_unified();
        // before show_rows: it adds the spacing to every row's height, and the list would jump
        // by that much whenever a row scrolled out
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        scroll.show_rows(ui, row_h, list.threads.len(), |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let by = std::mem::take(&mut self.list_scroll);
            if by != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -by));
            }
            if std::mem::take(&mut self.show_cursor) {
                if let Some(c) = self.cursor {
                    let top = ui.max_rect().top() + (c as f32 - range.start as f32) * row_h;
                    ui.scroll_to_rect(Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(10.0, row_h)), None);
                }
            }
            for i in range {
                let t = &list.threads[i];
                let own = if unified { owners.get(i).copied().unwrap_or(self.cur) } else { self.cur };
                let Some((me, labels)) = people.get(own) else { continue };
                self.row_ui(ui, i, t, row_h, me, labels, narrow, unified.then_some(own));
            }
        });
    }

    /// "Move 3 conversations" following the pointer while rows are dragged to the left column.
    pub fn drag_ghost(&mut self, ctx: &egui::Context) {
        let Some(ids) = &self.dragging else { return };
        if !ctx.input(|i| i.pointer.any_down()) {
            self.dragging = None; // let go somewhere else
            return;
        }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let pal = self.pal;
        let n = ids.len();
        let text = if n == 1 { "Move 1 conversation".to_string() } else { format!("Move {n} conversations") };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("drag_ghost")));
        let g = crate::bidi::no_wrap(&painter, text, bold(13.0), pal.accent_text);
        let r = Rect::from_min_size(p + vec2(14.0, 10.0), vec2(g.size().x + 50.0, 34.0));
        painter.rect_filled(r.translate(vec2(0.0, 2.0)).expand(1.0), CornerRadius::same(9), Color32::from_black_alpha(60));
        painter.rect_filled(r, CornerRadius::same(8), pal.accent);
        crate::bidi::text(&painter, pos2(r.left() + 18.0, r.center().y), Align2::CENTER_CENTER, icon::MAIL, icon_font(14.0), pal.accent_text);
        painter.galley(pos2(r.left() + 36.0, r.center().y - g.size().y / 2.0), g, pal.accent_text);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    /// Gmail's chips under the toolbar of search results: a time range and a few filters, each
    /// adding or taking away a search operator.
    fn search_chips(&mut self, ui: &mut egui::Ui, q: &str) {
        let pal = self.pal;
        let toks: Vec<String> = q.split_whitespace().map(String::from).collect();
        let has = |t: &str| toks.iter().any(|x| x.eq_ignore_ascii_case(t));
        let without = |f: &dyn Fn(&str) -> bool| toks.iter().filter(|x| !f(x)).cloned().collect::<Vec<_>>().join(" ");
        let mut next: Option<String> = None;
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            ui.add_space(16.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            let time = toks.iter().find_map(|t| t.strip_prefix("newer_than:").map(String::from));
            let label = match time.as_deref() {
                None => "Any time",
                Some("7d") => "Last 7 days",
                Some("30d") | Some("1m") => "Last 30 days",
                Some("1y") => "Last year",
                Some(_) => "Custom time",
            };
            let tr = crate::widgets::filter_chip(ui, label, time.is_some(), true, &pal);
            egui::Popup::menu(&tr).show(|ui| {
                ui.set_min_width(160.0);
                for (name, v) in [("Any time", ""), ("Last 7 days", "7d"), ("Last 30 days", "30d"), ("Last year", "1y")] {
                    if ui.button(name).clicked() {
                        let base = without(&|x: &str| x.starts_with("newer_than:"));
                        next = Some(if v.is_empty() { base } else { format!("{base} newer_than:{v}") });
                    }
                }
            });
            for (name, tok) in [("Is unread", "is:unread"), ("Has attachment", "has:attachment"), ("Starred", "is:starred")] {
                let on = has(tok);
                if crate::widgets::filter_chip(ui, name, on, false, &pal).clicked() {
                    next = Some(if on { without(&|x: &str| x.eq_ignore_ascii_case(tok)) } else { format!("{q} {tok}") });
                }
            }
            if ui.add(egui::Button::new(RichText::new("Advanced search").color(pal.link).size(13.0)).frame(false)).clicked() {
                self.adv = Some(crate::top::Advanced { words: q.to_string(), ..Default::default() });
            }
        });
        if let Some(n) = next {
            let n = n.trim().to_string();
            self.search = n.clone();
            self.acts.push(Act::Search(n));
        }
    }

    /// Checks or unchecks a row; with Shift, everything from the last one to it.
    fn pick(&mut self, i: usize, shift: bool) {
        let ids = self.thread_ids_in_view();
        let Some(id) = ids.get(i) else { return };
        match self.anchor.or(self.cursor).filter(|a| shift && *a < ids.len()) {
            Some(a) => {
                let on = !self.selected.contains(id);
                for id in &ids[a.min(i)..=a.max(i)] {
                    if on {
                        self.selected.insert(id.clone());
                    } else {
                        self.selected.remove(id);
                    }
                }
            }
            None => {
                if !self.selected.remove(id) {
                    self.selected.insert(id.clone());
                }
            }
        }
        self.all_matching = false;
        self.anchor = Some(i);
    }

    fn spinner(&self, ui: &mut egui::Ui) {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(28.0).color(self.pal.accent));
        });
    }

    fn list_toolbar(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let pal = self.pal;
        let ids = self.thread_ids_in_view();
        let n_sel = ids.iter().filter(|id| self.selected.contains(*id)).count();
        let any = n_sel > 0;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(12.0);
            // select checkbox with its menu
            let state = if n_sel == 0 { icon::BOX } else if n_sel == ids.len() { icon::BOX_CHECKED } else { icon::BOX_PARTIAL };
            if icon_btn(ui, state, "Select", 16.0, if any { pal.text } else { pal.dim }).clicked() {
                if any {
                    self.selected.clear();
                    self.all_matching = false;
                } else {
                    self.selected = ids.iter().cloned().collect();
                }
            }
            let menu = ui.add(egui::Button::new(RichText::new(icon::DOWN).font(icon_font(9.0)).color(pal.dim)).frame(false).min_size(vec2(14.0, 30.0)));
            egui::Popup::menu(&menu).show(|ui| {
                ui.set_min_width(160.0);
                let threads = self.list().map(|l| l.threads.clone()).unwrap_or_default();
                let pick = |f: &dyn Fn(&ThreadSummary) -> bool| threads.iter().filter(|t| f(t)).map(|t| t.id.clone()).collect::<std::collections::HashSet<_>>();
                if ui.button("All").clicked() {
                    self.selected = pick(&|_| true);
                }
                if ui.button("None").clicked() {
                    self.selected.clear();
                }
                if ui.button("Read").clicked() {
                    self.selected = pick(&|t| !t.unread());
                }
                if ui.button("Unread").clicked() {
                    self.selected = pick(&|t| t.unread());
                }
                if ui.button("Starred").clicked() {
                    self.selected = pick(&|t| t.starred());
                }
                if ui.button("Unstarred").clicked() {
                    self.selected = pick(&|t| !t.starred());
                }
            });
            ui.add_space(8.0);
            if any {
                let targets = self.targets();
                self.bulk_actions(ui, targets);
            } else {
                if icon_btn(ui, icon::REFRESH, "Refresh", 15.0, pal.dim).clicked() {
                    self.acts.push(Act::Refresh);
                }
                let more = icon_btn(ui, icon::MORE_V, "More", 15.0, pal.dim);
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(200.0);
                    if ui.button("Mark all as read").clicked() {
                        self.acts.push(Act::MarkAllRead);
                    }
                });
                if self.list().is_some_and(|l| l.loading) {
                    ui.add(egui::Spinner::new().size(14.0).color(pal.faint));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                let (page, has_next, est, count) = self.list().map_or((0, false, 0, 0), |l| (l.page, l.next.is_some(), l.est, l.threads.len()));
                let size = self.s.page_size as usize;
                let r = icon_btn(ui, icon::RIGHT, "Older", 12.0, if has_next { pal.dim } else { pal.line });
                if r.clicked() && has_next {
                    self.acts.push(Act::Page(1));
                }
                let l = icon_btn(ui, icon::LEFT, "Newer", 12.0, if page > 0 { pal.dim } else { pal.line });
                if l.clicked() && page > 0 {
                    self.acts.push(Act::Page(-1));
                }
                if n_sel > 0 && !narrow {
                    let n = if self.all_matching { self.selected.len() } else { n_sel };
                    ui.label(crate::bidi::wt(ui, RichText::new(format!("{} selected", thousands(n as u32))).size(12.0).strong().color(pal.text)));
                    ui.add_space(12.0);
                } else if count > 0 && !narrow {
                    let from = page * size + 1;
                    let to = page * size + count;
                    let of = if has_next || est as usize > to { format!(" of {}", if est as usize > to { thousands(est) } else { "many".into() }) } else { format!(" of {}", thousands(to as u32)) };
                    ui.label(crate::bidi::wt(ui, RichText::new(format!("{}–{}{of}", thousands(from as u32), thousands(to as u32))).size(12.0).color(pal.dim)));
                }
            });
        });
    }

    /// Archive, spam, delete, read, label… for checked conversations (and the open one).
    pub fn bulk_actions(&mut self, ui: &mut egui::Ui, ids: Vec<String>) {
        let pal = self.pal;
        let c = pal.dim;
        let n = ids.len();
        let plural = |one: &str, many: &str| if n == 1 { one.to_string() } else { format!("{n} {many}") };
        let in_trash = matches!(&self.folder, Folder::Label(l) if l == TRASH);
        let in_spam = matches!(&self.folder, Folder::Label(l) if l == SPAM);
        if !in_trash && !in_spam && self.any_has(&ids, INBOX) && icon_btn(ui, icon::ARCHIVE, "Archive (e)", 15.0, c).clicked() {
            self.acts.push(Act::Archive(ids.clone()));
        }
        if in_spam {
            if ui.button("Not spam").clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: vec![INBOX.into()], remove: vec![SPAM.into()], toast: Some(plural("Conversation moved to Inbox.", "conversations moved to Inbox.")), drop: true, undo: true });
            }
        } else if !in_trash && icon_btn(ui, icon::SPAM, "Report spam", 15.0, c).clicked() {
            self.acts.push(Act::Modify { ids: ids.clone(), add: vec![SPAM.into()], remove: vec![INBOX.into()], toast: Some(plural("Conversation marked as spam.", "conversations marked as spam.")), drop: true, undo: true });
        }
        if in_trash || in_spam {
            if ui.button("Delete forever").clicked() {
                self.acts.push(Act::DeleteForever(ids.clone()));
            }
            if in_trash && icon_btn(ui, icon::INBOX, "Move to Inbox", 15.0, c).clicked() {
                self.acts.push(Act::Untrash(ids.clone()));
            }
        } else if icon_btn(ui, icon::DELETE, "Delete", 15.0, c).clicked() {
            self.acts.push(Act::Trash(ids.clone()));
        }
        ui.add_space(8.0);
        let any_unread = self.any_has(&ids, UNREAD);
        if any_unread {
            if icon_btn(ui, icon::READ, "Mark as read", 15.0, c).clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: vec![], remove: vec![UNREAD.into()], toast: None, drop: false, undo: false });
            }
        } else if icon_btn(ui, icon::UNREAD, "Mark as unread", 15.0, c).clicked() {
            self.acts.push(Act::Modify { ids: ids.clone(), add: vec![UNREAD.into()], remove: vec![], toast: None, drop: false, undo: false });
            if self.open.is_some() {
                self.acts.push(Act::CloseThread);
            }
        }
        ui.add_space(8.0);
        if icon_btn(ui, icon::MOVE, "Move to", 15.0, c).clicked() {
            self.popup = Some(Popup::Labels { ids: ids.clone(), filter: String::new(), checked: HashMap::new(), mv: true });
        }
        if icon_btn(ui, icon::LABEL, "Labels", 15.0, c).clicked() {
            self.popup = Some(Popup::Labels { ids: ids.clone(), filter: String::new(), checked: HashMap::new(), mv: false });
        }
        let more = icon_btn(ui, icon::MORE_V, "More", 15.0, c);
        egui::Popup::menu(&more).show(|ui| {
            ui.set_min_width(220.0);
            // in a label's view: out of that label
            if let Some(l) = self.folder.home_label().filter(|h| *h != INBOX && !in_trash && !in_spam).and_then(|h| self.acct()?.labels.iter().find(|l| l.id == h)).cloned() {
                if ui.button(crate::bidi::wt(ui, format!("Remove label \"{}\" (y)", l.name))).clicked() {
                    self.acts.push(Act::Modify { ids: ids.clone(), add: vec![], remove: vec![l.id], toast: Some(format!("Removed from \"{}\".", l.name)), drop: true, undo: true });
                }
                ui.separator();
            }
            if ui.button("Mark as important").clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: vec![IMPORTANT.into()], remove: vec![], toast: Some("Marked as important.".into()), drop: false, undo: false });
            }
            if ui.button("Mark as not important").clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: vec![], remove: vec![IMPORTANT.into()], toast: Some("Marked as not important.".into()), drop: false, undo: false });
            }
            if ui.button("Add star").clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: vec![STARRED.into()], remove: vec![], toast: None, drop: false, undo: false });
            }
            if ui.button("Remove star").clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: vec![], remove: vec![STARRED.into()], toast: None, drop: false, undo: false });
            }
        });
    }

    fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let cur = match &self.folder {
            Folder::Tab(c) => c.clone(),
            _ => CAT_PERSONAL.to_string(),
        };
        let tabs: Vec<(String, u32, Vec<String>)> = match self.acct_mut() {
            Some(a) => TAB_COLORS[..4].iter().map(|(id, _, _, _)| {
                let Some((n, names)) = a.tabs.get(*id).cloned() else { return (id.to_string(), 0, vec![]) };
                // the first count ever is the baseline; after that "N new" is what came since the tab was last open
                let seen = a.tabs_seen.entry(id.to_string()).or_insert(n);
                if *id == cur || *seen > n {
                    *seen = n;
                }
                (id.to_string(), n - *seen, names)
            }).collect(),
            None => vec![],
        };
        let w = ui.available_width();
        let tw = (w / 4.0).min(256.0);
        let (bar, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
        for (k, (id, n, names)) in tabs.iter().enumerate() {
            let (_, name, ic, color) = TAB_COLORS[k];
            let color = if pal.dark { lighten(hex(color)) } else { hex(color) };
            let r = Rect::from_min_size(pos2(bar.left() + k as f32 * tw, bar.top()), vec2(tw, 56.0));
            let resp = ui.interact(r, Id::new(("tab", k)), Sense::click());
            let on = *id == cur;
            if resp.hovered() && !on {
                ui.painter().rect_filled(r, 0.0, pal.hover);
            }
            let fg = if on { color } else { pal.dim };
            crate::bidi::text(ui.painter(), pos2(r.left() + 30.0, r.center().y), Align2::CENTER_CENTER, ic, icon_font(18.0), fg);
            let show_new = k > 0 && *n > 0;
            let ny = if show_new && !names.is_empty() { r.center().y - 8.0 } else { r.center().y };
            let g = crate::bidi::no_wrap(ui.painter(), name.to_string(), if on { bold(14.0) } else { font(14.0) }, fg);
            let gw = g.size().x;
            ui.painter().galley(pos2(r.left() + 56.0, ny - g.size().y / 2.0), g, fg);
            if show_new {
                let t = format!("{n} new");
                let cg = crate::bidi::no_wrap(ui.painter(), t, bold(11.0), Color32::WHITE);
                let cr = Rect::from_min_size(pos2(r.left() + 64.0 + gw, ny - 9.0), vec2(cg.size().x + 12.0, 18.0));
                ui.painter().rect_filled(cr, CornerRadius::same(9), color);
                ui.painter().galley(cr.center() - cg.size() / 2.0, cg, Color32::WHITE);
                if !names.is_empty() {
                    let mut job = egui::text::LayoutJob::default();
                    let f = egui::TextFormat::simple(font(12.0), pal.dim);
                    for (k, n) in names.iter().enumerate() {
                        if k > 0 {
                            crate::bidi::append_isolated(&mut job, ", ", &f);
                        }
                        crate::bidi::append_isolated(&mut job, n, &f);
                    }
                    job.wrap = egui::text::TextWrapping::truncate_at_width(tw - 66.0);
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(r.left() + 56.0, r.center().y + 2.0), g, pal.dim);
                }
            }
            if on {
                let ur = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 3.0), pos2(r.right() - 8.0, r.bottom()));
                ui.painter().rect_filled(ur, CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, color);
            }
            if resp.clicked() {
                let f = if k == 0 { Folder::Inbox } else { Folder::Tab(id.clone()) };
                self.acts.push(Act::Go(f));
            }
        }
        ui.painter().hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, pal.line));
    }

    #[allow(clippy::too_many_arguments)]
    fn row_ui(&mut self, ui: &mut egui::Ui, i: usize, t: &ThreadSummary, h: f32, me: &str, labels: &HashMap<String, Label>, narrow: bool, owner: Option<usize>) {
        let pal = self.pal;
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        let unread = t.unread();
        let selected = self.selected.contains(&t.id);
        let open = self.open.as_deref() == Some(t.id.as_str());
        let hovered = resp.hovered() || resp.context_menu_opened();
        let mut fill = if selected || open { pal.row_selected } else if unread { pal.row_unread } else { pal.row_read };
        if open && !selected {
            fill = if pal.dark { crate::theme::mix(pal.panel, pal.nav_on, 0.55) } else { pal.nav_on };
        }
        ui.painter().rect_filled(r, 0.0, fill);
        if hovered {
            // Gmail lifts the row with a shadow
            ui.painter().rect_filled(Rect::from_min_max(r.left_bottom() - vec2(0.0, 1.0), r.right_bottom()), 0.0, Color32::from_black_alpha(if pal.dark { 120 } else { 40 }));
            ui.painter().rect_filled(Rect::from_min_max(r.left_top(), r.right_top() + vec2(0.0, 1.0)), 0.0, Color32::from_black_alpha(if pal.dark { 90 } else { 20 }));
        } else {
            ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, crate::theme::mix(pal.panel, pal.line, 0.55)));
        }
        if self.cursor == Some(i) {
            ui.painter().rect_filled(Rect::from_min_size(r.left_top(), vec2(3.0, h)), 0.0, pal.accent);
        }
        let cy = r.center().y;
        let mut x = r.left() + 12.0;
        // checkbox
        let cb = Rect::from_center_size(pos2(x + 14.0, cy), vec2(32.0, 32.0));
        if icon_at(ui, cb, Id::new(("cb", &t.id)), if selected { icon::BOX_CHECKED } else { icon::BOX }, "Select", 15.0, if selected { pal.text } else { pal.faint }, pal.hover).clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            self.pick(i, shift);
        }
        x += 32.0;
        // star
        let starred = t.starred();
        let sr = Rect::from_center_size(pos2(x + 14.0, cy), vec2(32.0, 32.0));
        if icon_at(ui, sr, Id::new(("star", &t.id)), if starred { icon::STAR_FILL } else { icon::STAR }, if starred { "Starred" } else { "Not starred" }, 15.0, if starred { pal.star } else { pal.faint }, pal.hover).clicked() {
            self.acts.push(Act::Modify { ids: vec![t.id.clone()], add: if starred { vec![] } else { vec![STARRED.into()] }, remove: if starred { vec![STARRED.into()] } else { vec![] }, toast: None, drop: false, undo: false });
        }
        x += 32.0;
        // importance marker (Settings → Importance markers)
        if !narrow && self.s.importance_markers {
            let important = t.important();
            let ir = Rect::from_center_size(pos2(x + 12.0, cy), vec2(28.0, 28.0));
            let ir_resp = ui.interact(ir, Id::new(("imp", &t.id)), Sense::click()).tip(if important { "Important because of your interactions" } else { "Click to teach Gmail this conversation is important." });
            draw_marker(ui, ir.center(), important, ir_resp.hovered(), &pal);
            if ir_resp.clicked() {
                self.acts.push(Act::Modify { ids: vec![t.id.clone()], add: if important { vec![] } else { vec![IMPORTANT.into()] }, remove: if important { vec![IMPORTANT.into()] } else { vec![] }, toast: Some(if important { "Marked as not important.".into() } else { "Marked as important.".into() }), drop: false, undo: false });
            }
            x += 30.0;
        }
        // the combined inbox: whose mail this is
        if let Some(a) = owner.and_then(|o| self.accts.get(o)) {
            let info = a.info.clone();
            let ar = Rect::from_center_size(pos2(x + 12.0, cy), vec2(22.0, 22.0));
            crate::widgets::avatar(ui, &mut self.images, ar, &info.name, &info.email, &info.picture);
            let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| ar.expand(3.0).contains(p)) && hovered;
            if over {
                resp.clone().tip(&info.email);
            }
            x += 32.0;
        }
        // senders
        let sender_w = if narrow { (r.right() - x - 80.0).max(60.0) } else { 168.0 };
        let (parts, n, draft) = if matches!(&self.folder, Folder::Label(l) if l == SENT) {
            // Sent shows who it went to
            let to = t.messages.last().map(|m| m.to.clone()).unwrap_or_default();
            let names: Vec<String> = crate::mime::parse_addresses(&to).iter().map(|a| short_name(&a.name, &a.email)).collect();
            (vec![(format!("To: {}", names.join(", ")), false)], t.messages.len(), false)
        } else {
            t.senders(me)
        };
        let mut job = egui::text::LayoutJob::default();
        for (k, (name, unread_part)) in parts.iter().enumerate() {
            if k > 0 {
                crate::bidi::append_isolated(&mut job, ", ", &egui::TextFormat::simple(font(14.0), pal.dim));
            }
            let f = if *unread_part { bold(14.0) } else { font(14.0) };
            crate::bidi::append_isolated(&mut job, name, &egui::TextFormat::simple(f, if *unread_part || unread { pal.text } else { pal.dim }));
        }
        if draft {
            crate::bidi::append_isolated(&mut job, if parts.is_empty() { "" } else { ", " }, &egui::TextFormat::simple(font(14.0), pal.dim));
            job.append("Draft", 0.0, egui::TextFormat::simple(font(14.0), pal.red));
        }
        if n > 1 {
            job.append(&format!(" {n}"), 0.0, egui::TextFormat::simple(font(12.0), pal.faint));
        }
        // each name is already in visual order (its own island), so plain layout from here
        job.wrap = egui::text::TextWrapping::truncate_at_width(sender_w - 8.0);
        let sg = ui.painter().layout_job(job);
        ui.painter().galley(pos2(x, cy - sg.size().y / 2.0), sg, pal.text);
        x += sender_w;
        // right side: date or hover actions
        let date_w = 80.0;
        let right = r.right() - 16.0;
        let show_actions = hovered && self.s.hover_actions && !narrow;
        if show_actions {
            let mut ax = right - 16.0;
            let mut acts: Vec<(&str, &str, u8)> = vec![];
            if t.has(INBOX) && !self.folder.is_trash_or_spam() {
                acts.push((icon::ARCHIVE, "Archive", 0));
            }
            acts.push((icon::DELETE, if self.folder.is_trash_or_spam() { "Delete forever" } else { "Delete" }, 1));
            acts.push((if unread { icon::READ } else { icon::UNREAD }, if unread { "Mark as read" } else { "Mark as unread" }, 2));
            for (ic, tip, k) in acts.into_iter().rev() {
                let ar = Rect::from_center_size(pos2(ax, cy), vec2(34.0, 34.0));
                if icon_at(ui, ar, Id::new(("ra", &t.id, k)), ic, tip, 15.0, pal.dim, pal.hover).clicked() {
                    let ids = vec![t.id.clone()];
                    match k {
                        0 => self.acts.push(Act::Archive(ids)),
                        1 if self.folder.is_trash_or_spam() => self.acts.push(Act::DeleteForever(ids)),
                        1 => self.acts.push(Act::Trash(ids)),
                        _ => self.acts.push(Act::Modify { ids, add: if unread { vec![] } else { vec![UNREAD.into()] }, remove: if unread { vec![UNREAD.into()] } else { vec![] }, toast: None, drop: false, undo: false }),
                    }
                }
                ax -= 38.0;
            }
        } else {
            let d = list_date(t.date());
            crate::bidi::text(ui.painter(), pos2(right, cy), Align2::RIGHT_CENTER, d, if unread { bold(12.0) } else { font(12.0) }, if unread { pal.text } else { pal.dim });
            if t.attachment {
                crate::bidi::text(ui.painter(), pos2(right - 62.0, cy), Align2::RIGHT_CENTER, icon::ATTACH, icon_font(13.0), pal.faint);
            }
        }
        // subject and snippet (with label chips first)
        let end = right - if show_actions { 130.0 } else { date_w };
        if !narrow || true {
            let mut cx = if narrow { r.left() + 76.0 } else { x };
            let line_y = if narrow { cy } else { cy };
            if narrow {
                // narrow list (reading pane): subject below the sender would need two lines;
                // keep one line with the subject after the sender instead
                cx = x;
            }
            let user_labels: Vec<&Label> = t.labels().iter().filter_map(|id| labels.get(id)).filter(|l| !l.system && self.folder != Folder::Label(l.id.clone())).collect();
            let inbox_chip = self.s.inbox_chip && (matches!(self.folder, Folder::All | Folder::Label(_)) || self.folder.searched().is_some()) && t.has(INBOX) && !self.folder.is_inbox();
            if inbox_chip && cx + 60.0 < end {
                let g = crate::bidi::no_wrap(ui.painter(), "Inbox", font(12.0), pal.dim);
                let cr = Rect::from_min_size(pos2(cx, line_y - 9.0), vec2(g.size().x + 10.0, 18.0));
                ui.painter().rect_filled(cr, CornerRadius::same(4), pal.chip);
                ui.painter().galley(pos2(cr.left() + 5.0, cr.center().y - g.size().y / 2.0), g, pal.dim);
                cx = cr.right() + 6.0;
            }
            for l in user_labels.iter().take(3) {
                let (bg, fg) = label_colors(l, &pal);
                let name = l.name.rsplit('/').next().unwrap_or(&l.name).to_string();
                let g = crate::bidi::no_wrap(ui.painter(), name, font(12.0), fg);
                if cx + g.size().x + 20.0 > end {
                    break;
                }
                let cr = Rect::from_min_size(pos2(cx, line_y - 9.0), vec2(g.size().x + 10.0, 18.0));
                ui.painter().rect_filled(cr, CornerRadius::same(4), bg);
                ui.painter().galley(pos2(cr.left() + 5.0, cr.center().y - g.size().y / 2.0), g, fg);
                cx = cr.right() + 6.0;
            }
            let subject = if t.subject.trim().is_empty() { "(no subject)".to_string() } else { t.subject.clone() };
            let avail = (end - cx - 8.0).max(10.0);
            {
                // subject (bold when unread) - snippet (dim); fix_job orders mixed text and cuts it
                let mut job = egui::text::LayoutJob::default();
                job.append(&subject, 0.0, egui::TextFormat::simple(if unread { bold(14.0) } else { font(14.0) }, pal.text));
                if self.s.show_snippets && !t.snippet.is_empty() {
                    job.append(" - ", 0.0, egui::TextFormat::simple(font(14.0), pal.dim));
                    job.append(&t.snippet, 0.0, egui::TextFormat::simple(font(14.0), pal.dim));
                }
                job.wrap = egui::text::TextWrapping::truncate_at_width(avail);
                let g = crate::bidi::layout(ui.painter(), job);
                ui.painter().galley(pos2(cx, cy - g.size().y / 2.0), g, pal.text);
            }
        }
        // dragged onto a folder or label on the left: the checked ones if this is one of them
        if resp.drag_started() {
            let ids = if self.selected.contains(&t.id) { self.targets() } else { vec![t.id.clone()] };
            self.dragging = Some(ids);
        }
        // the whole row opens the conversation (clicks on the buttons above were taken first)
        if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            if m.ctrl || m.shift {
                self.pick(i, m.shift);
            } else if self.folder == Folder::Label(DRAFT.into()) || t.messages.iter().all(|m| m.labels.iter().any(|l| l == DRAFT)) {
                self.acts.push(Act::EditDraft(t.id.clone()));
            } else {
                self.cursor = Some(i);
                self.anchor = Some(i);
                self.acts.push(Act::Open(t.id.clone()));
            }
        }
        let id = t.id.clone();
        let tsum = t.clone();
        resp.context_menu(|ui| {
            ui.set_min_width(220.0);
            let ids = if self.selected.contains(&id) { self.targets() } else { vec![id.clone()] };
            let unread = tsum.unread();
            for (name, kind) in [("Reply", Kind::Reply), ("Reply to all", Kind::ReplyAll), ("Forward", Kind::Forward)] {
                if ui.button(name).clicked() {
                    self.acts.push(Act::OpenReply(id.clone(), kind));
                }
            }
            ui.separator();
            if !self.folder.is_trash_or_spam() && self.any_has(&ids, INBOX) && ui.button("Archive").clicked() {
                self.acts.push(Act::Archive(ids.clone()));
            }
            if ui.button("Delete").clicked() {
                self.acts.push(Act::Trash(ids.clone()));
            }
            if ui.button(if unread { "Mark as read" } else { "Mark as unread" }).clicked() {
                self.acts.push(Act::Modify { ids: ids.clone(), add: if unread { vec![] } else { vec![UNREAD.into()] }, remove: if unread { vec![UNREAD.into()] } else { vec![] }, toast: None, drop: false, undo: false });
            }
            ui.separator();
            if ui.button("Move to").clicked() {
                self.popup = Some(Popup::Labels { ids: ids.clone(), filter: String::new(), checked: HashMap::new(), mv: true });
            }
            if ui.button("Label as").clicked() {
                self.popup = Some(Popup::Labels { ids: ids.clone(), filter: String::new(), checked: HashMap::new(), mv: false });
            }
            ui.separator();
            if let Some(m) = tsum.messages.first() {
                let who = if m.from_name.is_empty() { m.from_email.clone() } else { m.from_name.clone() };
                if ui.button(crate::bidi::wt(ui, format!("Find emails from {who}"))).clicked() {
                    self.acts.push(Act::Search(format!("from:{}", m.from_email)));
                }
            }
        });
        let _ = chip;
    }
}

fn lighten(c: Color32) -> Color32 {
    Color32::from_rgb(c.r() / 2 + 110, c.g() / 2 + 110, c.b() / 2 + 110)
}

/// Gmail's importance marker: a small tag shape, yellow when important.
pub fn draw_marker(ui: &egui::Ui, c: egui::Pos2, on: bool, hover: bool, pal: &crate::theme::Pal) {
    let pts = vec![pos2(c.x - 8.0, c.y - 5.5), pos2(c.x + 4.0, c.y - 5.5), pos2(c.x + 9.0, c.y), pos2(c.x + 4.0, c.y + 5.5), pos2(c.x - 8.0, c.y + 5.5), pos2(c.x - 4.0, c.y)];
    if on {
        ui.painter().add(egui::Shape::convex_polygon(pts, pal.important, Stroke::NONE));
    } else {
        let col = if hover { pal.dim } else { pal.faint.gamma_multiply(0.7) };
        ui.painter().add(egui::Shape::closed_line(pts, Stroke::new(1.0, col)));
    }
}
