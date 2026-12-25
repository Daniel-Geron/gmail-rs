//! The conversation list: toolbar, inbox tabs and rows, as in Gmail.

use crate::app::{Act, App, Popup};
use crate::bidi::Tip;
use crate::clips::RowClips;
use crate::compose::Kind;
use crate::config::Density;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::{bold, font, hex, icon, icon_font, label_colors};
use crate::widgets::{Rows, chip, icon_at, icon_btn, lit, menu_item, menu_line, menu_rows, thousands, tool_btn, tool_gap, tool_sep};
use egui::{Align, Align2, Color32, CornerRadius, Id, Layout, Rect, RichText, Sense, Stroke, pos2, vec2};
use std::collections::HashMap;

pub(crate) const TAB_COLORS: [(&str, &str, &str, u32); 5] = [
    (CAT_PERSONAL, "Primary", icon::INBOX, 0x0b57d0),
    (CAT_PROMOTIONS, "Promotions", icon::TAG, 0x188038),
    (CAT_SOCIAL, "Social", icon::PEOPLE, 0x1a73e8),
    (CAT_UPDATES, "Updates", icon::INFO, 0xe37400),
    (CAT_FORUMS, "Forums", icon::CHAT, 0x7627bb),
];

/// "a", "a and b", "a, b and c", "a, b and 3 others"
fn some_of(who: &[String]) -> String {
    match who {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, ..] => format!("{a}, {b} and {} others", who.len() - 2),
    }
}

impl App {
    /// The combined inbox without some of the accounts: which ones, and what can be done.
    fn missing_ui(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.folder.is_unified() || self.demo {
            return false;
        }
        let pal = self.pal;
        let failed = |a: &&crate::mail::Account| a.signed_out() || a.lists.get(&self.folder).is_some_and(|l| l.error.is_some());
        let (out, rest): (Vec<_>, Vec<_>) = self.accts.iter().filter(failed).partition(|a| a.signed_out());
        let names = |v: Vec<&crate::mail::Account>| v.iter().map(|a| a.info.email.clone()).collect::<Vec<String>>();
        let (out, rest) = (names(out), names(rest));
        let mut line = |ui: &mut egui::Ui, text: String, offer: &str, act: Act| {
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 2, bottom: 8 }).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(crate::bidi::wt(ui, RichText::new(text).color(pal.dim).size(13.0)));
                    if crate::widgets::link(ui, &pal, None, offer).clicked() {
                        self.acts.push(act);
                    }
                });
            });
        };
        if let Some(first) = out.first() {
            let text = format!("{} {} signed out: no new mail from there.", some_of(&out), if out.len() == 1 { "is" } else { "are" });
            line(ui, text, "Sign in", Act::SignInAs(first.clone()));
        }
        if !rest.is_empty() {
            line(ui, format!("Couldn't load {}.", some_of(&rest)), "Try again", Act::Refresh);
        }
        !out.is_empty() || !rest.is_empty()
    }

    pub fn list_ui(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let pal = self.pal;
        self.list_toolbar(ui);
        if self.folder.is_inbox() && self.tabs_on() {
            self.tabs_ui(ui);
        }
        if let Some(q) = self.folder.searched().map(String::from) {
            self.search_chips(ui, &q);
        }
        // "All 50 conversations on this page are selected. Select all 1,234 conversations in Inbox"
        let (shown, est, more) = self.list().map_or((0, 0, false), |l| (l.threads.len(), l.est, l.next.is_some() || l.page > 0));
        if shown > 1 && (more || est as usize > shown || self.all_matching) && !self.folder.is_unified() && self.page_selected() {
            let place = self.folder.searched().is_none().then(|| self.folder.title(self.labels_here()));
            ui.vertical_centered(|ui| {
                egui::Frame::new().fill(pal.hover).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let what = if self.all_matching {
                            match &place {
                                Some(p) => format!("All {} conversations in {p} are selected.", thousands(self.selected.len() as u32)),
                                None => "All conversations in this search have been selected.".to_string(),
                            }
                        } else {
                            format!("All {shown} conversations on this page are selected.")
                        };
                        let offer = match &place {
                            _ if self.all_matching => "Clear selection".to_string(),
                            Some(p) if est as usize > shown => format!("Select all {} conversations in {p}", thousands(est)),
                            Some(p) => format!("Select all conversations in {p}"),
                            None => "Select all conversations that match this search".into(),
                        };
                        // (in the middle)
                        let wide = |t: &str| crate::bidi::no_wrap(ui.painter(), t, font(14.0), pal.text).size().x;
                        let w = wide(&what) + 12.0 + if self.selecting { 24.0 } else { wide(&offer) };
                        ui.add_space(((ui.available_width() - w) / 2.0).max(8.0));
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.label(crate::bidi::wt(ui, RichText::new(what).font(font(14.0)).color(pal.text)));
                        if self.selecting {
                            ui.add(egui::Spinner::new().size(14.0).color(pal.accent)).tip("Looking for all of them…");
                        } else if crate::widgets::link(ui, &pal, None, &offer).clicked() {
                            if self.all_matching {
                                self.selected.clear();
                                self.all_matching = false;
                            } else {
                                self.acts.push(Act::SelectAllMatching);
                            }
                        }
                    });
                });
            });
        }
        let Some(mut list) = self.list().cloned() else {
            self.spinner(ui);
            return;
        };
        // (what's in the trash is only shown there)
        if let Some(bin) = self.bin() {
            for t in &mut list.threads {
                if let Some(some) = t.partly(bin) {
                    *t = some;
                }
            }
        }
        if list.threads.is_empty() {
            if let Some(e) = list.error.as_ref().filter(|_| !self.folder.is_unified()) {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(crate::bidi::wt(ui, RichText::new(crate::sending::plain(e)).color(pal.dim)));
                    if !crate::outbox::signed_out(e) {
                        ui.add_space(6.0);
                        if crate::widgets::link(ui, &pal, None, "Try again").clicked() {
                            self.acts.push(Act::Refresh);
                        }
                    }
                });
            } else if list.loading || !list.loaded {
                self.spinner(ui);
                ui.add_space(16.0);
                self.held_ui(ui);
            } else if self.missing_ui(ui) {
                // (whether there's mail in the others isn't known)
            } else {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    let text = match &self.folder {
                        f if f.searched().is_some() => "No messages matched your search. Try using search options such as sender, date, size and more.".to_string(),
                        Folder::Label(l) if l == SPAM => "Hooray, no spam here!".into(),
                        Folder::Label(l) if l == TRASH => "No conversations in Trash.".into(),
                        Folder::Label(l) if l == STARRED => "No starred messages. Stars let you give messages a special status to make them easier to find. To star a message, click on the star outline beside any message or conversation.".into(),
                        Folder::Label(l) if l == DRAFT => "You don't have any saved drafts. Saving a draft allows you to keep a message you aren't ready to send yet.".into(),
                        Folder::Label(l) if l == SENT => "No sent messages! Send one now!".into(),
                        Folder::Label(l) if l == SNOOZED => "No snoozed conversations. A snoozed one comes back to the top of your inbox when you need it.".into(),
                        Folder::Label(l) if l == SCHEDULED => "No scheduled messages.".into(),
                        Folder::Label(l) if l == IMPORTANT => "No important messages.".into(),
                        Folder::Inbox if !self.tabs_on() => "Your inbox is empty.".into(),
                        Folder::Tab(_) | Folder::Inbox => "Your Primary tab is empty.".into(),
                        Folder::All => "No conversations.".into(),
                        Folder::Unified(_) => "All your inboxes are empty.".into(),
                        _ => "There are no conversations with this label.".into(),
                    };
                    ui.set_max_width(520.0f32.min(ui.available_width() - 32.0));
                    ui.label(crate::bidi::wt(ui, RichText::new(text).color(pal.dim)));
                    if let Some(q) = self.folder.searched().filter(|q| !q.is_empty()).map(String::from) {
                        ui.add_space(6.0);
                        if crate::widgets::link(ui, &pal, None, "Search options").clicked() {
                            self.open_options(&q, &ui.ctx().clone());
                        }
                    }
                });
            }
            return;
        }
        self.missing_ui(ui);
        self.held_ui(ui);
        if self.folder == Folder::Label(SCHEDULED.into()) {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(crate::bidi::wt(ui, RichText::new("Messages in Scheduled will be sent at their scheduled time.").color(pal.dim).size(13.0)));
            });
            ui.add_space(6.0);
            crate::widgets::hline(ui, pal.line);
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
                    let n = list.est as usize;
                    let what = if n > list.threads.len() { format!("all {} conversations", thousands(n as u32)) } else { "all conversations".into() };
                    self.popup = Some(Popup::Confirm { title: "Confirm deleting messages", text: format!("This action will affect {what} in {}. Are you sure you want to continue?", self.folder.title(self.labels_here())), ok: "OK".into(), act: Act::EmptyFolder(label.clone()) });
                }
            });
            crate::widgets::hline(ui, pal.line);
        }
        let row_h = match self.s.density {
            // (beside an open conversation: who, the subject and the snippet under each other)
            Density::Compact if narrow => 52.0,
            _ if narrow && self.s.show_snippets => 80.0,
            _ if narrow => 60.0,
            Density::Default => 40.0,
            Density::Comfortable => 40.0,
            Density::Compact => 32.0,
        };
        let owners = self.merged_from.clone();
        let unified = self.folder.is_unified();
        let own = |i: usize, cur: usize| if unified { owners.get(i).copied().unwrap_or(cur) } else { cur };
        // the rows' files; in the default density with their names, which makes those rows higher
        let files: Vec<RowClips> = list.threads.iter().enumerate().map(|(i, t)| self.row_clips(own(i, self.cur), t)).collect();
        let named = self.s.density == Density::Default && !narrow;
        let mut tops = vec![0.0f32];
        for f in &files {
            tops.push(tops[tops.len() - 1] + row_h + if named && f.file { crate::clips::ROOM } else { 0.0 });
        }
        let mut scroll = egui::ScrollArea::vertical().id_salt(("list", if self.folder.is_unified() { usize::MAX } else { self.cur }, format!("{:?}", self.folder))).auto_shrink([false, false]);
        if self.list_scroll_top {
            self.list_scroll_top = false;
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        // per account: its address and labels (the combined inbox shows several)
        let people: Vec<(String, HashMap<String, Label>)> = self.accts.iter().map(|a| (a.info.email.to_lowercase(), a.labels.iter().map(|l| (l.id.clone(), l.clone())).collect())).collect();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        // what to ask about the rows on screen: their account, newest message, and messages with
        // files whose names aren't known
        let mut ask: Vec<(usize, String, Vec<String>)> = vec![];
        scroll.show_viewport(ui, |ui, view| {
            ui.set_height(tops[tops.len() - 1]);
            let all = ui.max_rect();
            let first = tops.partition_point(|y| *y <= view.min.y).saturating_sub(1);
            let end = tops.partition_point(|y| *y < view.max.y).min(files.len());
            let by = std::mem::take(&mut self.list_scroll);
            if by != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -by));
            }
            if std::mem::take(&mut self.show_cursor) {
                if let Some(c) = self.cursor.filter(|c| *c < files.len()) {
                    ui.scroll_to_rect(Rect::from_min_max(pos2(all.left(), all.top() + tops[c]), pos2(all.left() + 10.0, all.top() + tops[c + 1])), None);
                }
            }
            let rows = Rect::from_min_max(pos2(all.left(), all.top() + tops[first]), pos2(all.right(), all.top() + tops[end.max(first)]));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rows), |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.skip_ahead_auto_ids(first);
                for i in first..end {
                    let (t, own) = (&list.threads[i], own(i, self.cur));
                    let Some((me, labels)) = people.get(own) else { continue };
                    self.row_ui(ui, i, t, row_h, tops[i + 1] - tops[i], &files[i], me, labels, narrow, unified.then_some(own));
                    if !ask.iter().any(|a| a.0 == own) {
                        ask.push((own, String::new(), vec![]));
                    }
                    let Some((_, newest, unnamed)) = ask.iter_mut().find(|a| a.0 == own) else { continue };
                    for m in t.messages.iter().filter(|m| !m.id.starts_with("out:")) {
                        if crate::clips::older(newest, &m.id).is_lt() {
                            *newest = m.id.clone();
                        }
                    }
                    if named {
                        unnamed.extend(files[i].unnamed.iter().cloned());
                    }
                }
            });
        });
        for (own, newest, unnamed) in ask {
            self.ask_clips(own, &newest, unnamed);
        }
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

    /// Checks or unchecks a row; with Shift, everything from the last one to it.
    fn pick(&mut self, i: usize, shift: bool) {
        let ids = self.thread_ids_in_view();
        let Some(id) = ids.get(i) else { return };
        // (what's on other pages isn't meant any more)
        if std::mem::take(&mut self.all_matching) {
            self.selected.retain(|s| ids.contains(s));
        }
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
        self.anchor = Some(i);
    }

    /// Why there's a wait: Gmail lets an app read only so much in a minute.
    fn held_ui(&self, ui: &mut egui::Ui) {
        let waits = |a: &crate::mail::Account| a.lists.get(&self.folder).is_some_and(|l| l.loading).then(|| a.api.as_ref()?.held()).flatten();
        let secs = self.accts.iter().enumerate().filter(|(i, _)| self.folder.is_unified() || *i == self.cur).filter_map(|(_, a)| waits(a)).fold(0.0, f32::max);
        if secs < 2.0 {
            return;
        }
        ui.vertical_centered(|ui| {
            let text = format!("Gmail lets an app read only so much mail in a minute. The list goes on in {} seconds.", secs.ceil());
            ui.label(crate::bidi::wt(ui, RichText::new(text).font(font(13.0)).color(self.pal.dim)));
        });
        ui.add_space(6.0);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }

    fn spinner(&self, ui: &mut egui::Ui) {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(28.0).color(self.pal.accent));
        });
    }

    fn list_toolbar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ids = self.thread_ids_in_view();
        let n_sel = ids.iter().filter(|id| self.selected.contains(*id)).count();
        let any = n_sel > 0;
        ui.add_space(4.0);
        self.tool_at = [None, None, None, Some(ui.cursor().min + vec2(70.0, 44.0))];
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(9.0);
            // select checkbox with its menu
            let state = if n_sel == 0 { icon::BOX } else if n_sel == ids.len() { icon::BOX_CHECKED } else { icon::BOX_PARTIAL };
            let all = icon_btn(ui, state, "Select", 15.0, if any { pal.text } else { pal.dim });
            self.first_tool(&all);
            if all.clicked() {
                if any {
                    self.selected.clear();
                    self.all_matching = false;
                } else {
                    self.selected = ids.iter().cloned().collect();
                }
            }
            let (mr, menu) = ui.allocate_exact_size(vec2(16.0, 30.0), Sense::click());
            if lit(&menu) {
                ui.painter().rect_filled(mr, CornerRadius::same(4), pal.hover);
            }
            crate::widgets::triangle(ui.painter(), mr.center(), pal.dim);
            let menu = menu.tip("Select…");
            egui::Popup::menu(&menu).show(|ui| {
                crate::theme::menu_pad(ui);
                ui.set_min_width(160.0);
                let threads = self.list().map(|l| l.threads.clone()).unwrap_or_default();
                let which: [(&str, &dyn Fn(&ThreadSummary) -> bool); 6] = [("All", &|_| true), ("None", &|_| false), ("Read", &|t| !t.unread()), ("Unread", &|t| t.unread()), ("Starred", &|t| t.starred()), ("Unstarred", &|t| !t.starred())];
                for (name, f) in which {
                    if ui.menu_btn(name) {
                        self.selected = threads.iter().filter(|t| f(t)).map(|t| t.id.clone()).collect();
                        self.all_matching = false;
                    }
                }
            });
            ui.spacing_mut().item_spacing.x = tool_gap(ui);
            ui.add_space(8.0);
            if any {
                let targets = self.targets();
                self.bulk_actions(ui, targets);
            } else {
                if tool_btn(ui, icon::REFRESH, "Refresh", pal.dim).clicked() {
                    self.acts.push(Act::Refresh);
                }
                let more = tool_btn(ui, icon::MORE_V, "More (.)", pal.dim);
                self.more_tools(&more);
                egui::Popup::menu(&more).show(|ui| {
                    crate::theme::menu_pad(ui);
                    ui.set_min_width(200.0);
                    if ui.menu_btn("Mark all as read") {
                        self.acts.push(Act::MarkAllRead);
                    }
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new("Select messages to see more actions").font(font(13.0)).italics().color(pal.faint));
                        ui.add_space(12.0);
                    });
                    ui.add_space(4.0);
                });
                if self.list().is_some_and(|l| l.loading) {
                    ui.add(egui::Spinner::new().size(14.0).color(pal.faint));
                }
            }
            // (never over the others)
            if ui.available_width() < 76.0 {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                let (page, has_next, est, count) = self.list().map_or((0, false, 0, 0), |l| (l.page, l.next.is_some(), l.est, l.threads.len()));
                let size = self.s.page_size as usize;
                let r = tool_btn(ui, icon::RIGHT, "Older", if has_next { pal.dim } else { pal.line });
                if r.clicked() && has_next {
                    self.acts.push(Act::Page(1));
                }
                let l = tool_btn(ui, icon::LEFT, "Newer", if page > 0 { pal.dim } else { pal.line });
                if l.clicked() && page > 0 {
                    self.acts.push(Act::Page(-1));
                }
                ui.add_space(8.0);
                if count > 0 {
                    let from = page * size + 1;
                    let to = page * size + count;
                    let of = if has_next || est as usize > to { format!(" of {}", if est as usize > to { thousands(est) } else { "many".into() }) } else { format!(" of {}", thousands(to as u32)) };
                    let g = crate::bidi::no_wrap(ui.painter(), format!("{}–{}{of}", thousands(from as u32), thousands(to as u32)), font(12.0), pal.dim);
                    // (beside a conversation, with buttons for what's selected, there's no room)
                    if ui.available_width() > g.size().x + 8.0 {
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        ui.painter().galley(r.min, g, pal.dim);
                    }
                }
            });
        });
    }

    /// Those of them whose labels are known: after "Select all conversations" it's the ones on
    /// this page (they come first, see [`App::targets`]).
    fn seen_of<'a>(&self, ids: &'a [String]) -> &'a [String] {
        if self.all_matching { &ids[..ids.len().min(self.list().map_or(0, |l| l.threads.len()))] } else { ids }
    }

    /// Archive, spam, delete, read, label… for checked conversations (and the open one).
    pub fn bulk_actions(&mut self, ui: &mut egui::Ui, ids: Vec<String>) {
        let pal = self.pal;
        let c = pal.dim;
        let n = ids.len();
        // (where there's no room for all of them, the last ones are in ⋮)
        let few = ui.available_width() < 350.0;
        let seen = self.seen_of(&ids);
        let is = |l: &str| self.folder == Folder::Label(l.into());
        let (in_trash, in_spam) = (is(TRASH), is(SPAM));
        // drafts can only be thrown away, and what's to be sent later be stopped
        let special = if is(DRAFT) { Some((if n == 1 { "Discard draft" } else { "Discard drafts" }, Act::DiscardDrafts(ids.clone()))) } else if is(SCHEDULED) { Some(("Cancel send", Act::CancelSends(ids.clone()))) } else { None };
        if let Some((text, act)) = special {
            if ui.button(text).clicked() {
                self.acts.push(act);
            }
            tool_sep(ui, pal.line);
            self.sort_buttons(ui, ids, false);
            return;
        }
        // Gmail's order: archive, report, delete | read, snooze | move, labels | more
        let (archivable, any_unread) = (self.any_has(seen, INBOX), self.any_has(seen, UNREAD));
        if !in_trash && !in_spam && archivable && tool_btn(ui, icon::ARCHIVE, "Archive (e)", c).clicked() {
            self.acts.push(Act::Archive(ids.clone()));
        }
        if in_spam {
            if ui.button("Not spam").clicked() {
                self.not_spam(ids.clone());
            }
        } else if !in_trash && tool_btn(ui, icon::SPAM, "Report spam (!)", c).clicked() {
            self.acts.push(Act::spam(ids.clone()));
        }
        if in_trash || in_spam {
            if ui.button("Delete forever").clicked() {
                self.acts.push(Act::DeleteForever(ids.clone()));
            }
            if in_trash && tool_btn(ui, icon::TO_INBOX, "Move to Inbox", c).clicked() {
                self.acts.push(Act::Untrash(ids.clone()));
            }
        } else if tool_btn(ui, icon::DELETE, "Delete (#)", c).clicked() {
            self.acts.push(Act::Trash(ids.clone()));
        }
        tool_sep(ui, pal.line);
        if any_unread {
            if tool_btn(ui, icon::READ, "Mark as read (Shift+I)", c).clicked() {
                self.acts.push(Act::unread(ids.clone(), false));
            }
        } else if tool_btn(ui, icon::UNREAD, "Mark as unread (Shift+U)", c).clicked() {
            self.acts.push(Act::unread(ids.clone(), true));
            if self.open.is_some() {
                self.acts.push(Act::CloseThread);
            }
        }
        let in_snoozed = matches!(&self.folder, Folder::Label(l) if l == SNOOZED);
        if in_snoozed {
            if ui.button("Unsnooze").clicked() {
                self.acts.push(Act::Unsnooze(ids.clone()));
            }
        } else if let Some(under) = (!in_trash && !in_spam && !few).then(|| self.menu_btn(ui, 0, icon::CLOCK, "Snooze (b)")).filter(|b| b.1).map(|b| b.0) {
            self.open_menu(Popup::Snooze { ids: ids.clone(), pick: None }, under);
        }
        if !few {
            tool_sep(ui, pal.line);
        }
        self.sort_buttons(ui, ids, few);
    }

    /// The toolbar's first button: "," puts the keyboard there. (Then the arrows and Tab go on.)
    pub(crate) fn first_tool(&mut self, r: &egui::Response) {
        if std::mem::take(&mut self.to_tools) {
            r.request_focus();
        }
    }

    /// The toolbar's ⋮: "." opens it, too.
    fn more_tools(&mut self, r: &egui::Response) {
        if std::mem::take(&mut self.to_more) {
            egui::Popup::open_id(&r.ctx, egui::Popup::default_response_id(r));
        }
    }

    /// A toolbar button with a menu of its own: where that goes, and whether it was clicked.
    fn menu_btn(&mut self, ui: &mut egui::Ui, kind: usize, ic: &str, tip: &str) -> (Option<egui::Pos2>, bool) {
        let resp = tool_btn(ui, ic, tip, self.pal.dim);
        self.tool_at[kind] = Some(resp.rect.left_bottom() + vec2(0.0, 2.0));
        (self.tool_at[kind], resp.clicked())
    }

    /// Move to, Labels and ⋮. `few`: there's only room for the last one, so they're in it.
    fn sort_buttons(&mut self, ui: &mut egui::Ui, ids: Vec<String>, few: bool) {
        let pal = self.pal;
        let c = pal.dim;
        let n = ids.len();
        let is = |l: &str| self.folder == Folder::Label(l.into());
        let (in_trash, in_spam) = (is(TRASH), is(SPAM));
        if !few {
            if let (under, true) = self.menu_btn(ui, 2, icon::MOVE, "Move to (v)") {
                self.open_menu(Popup::labels(ids.clone(), true), under);
            }
            if let (under, true) = self.menu_btn(ui, 1, icon::LABEL, "Labels (l)") {
                self.open_menu(Popup::labels(ids.clone(), false), under);
            }
        }
        let more = tool_btn(ui, icon::MORE_V, "More (.)", c);
        let under = Some(more.rect.left_bottom() + vec2(0.0, 2.0));
        if few {
            self.tool_at[..3].fill(under);
        }
        self.more_tools(&more);
        egui::Popup::menu(&more).show(|ui| {
            menu_rows(ui, 230.0);
            if few {
                let snoozed = self.folder.home_label() == Some(SNOOZED);
                if !in_trash && !in_spam && !snoozed && menu_item(ui, &pal, icon::CLOCK, "Snooze") {
                    self.open_menu(Popup::Snooze { ids: ids.clone(), pick: None }, under);
                }
                if menu_item(ui, &pal, icon::MOVE, "Move to") {
                    self.open_menu(Popup::labels(ids.clone(), true), under);
                }
                if menu_item(ui, &pal, icon::LABEL, "Labels") {
                    self.open_menu(Popup::labels(ids.clone(), false), under);
                }
                menu_line(ui);
            }
            // in a label's view: out of that label
            if let Some(l) = self.folder.home_label().filter(|h| *h != INBOX && !in_trash && !in_spam).and_then(|h| self.acct()?.labels.iter().find(|l| l.id == h)).cloned() {
                if menu_item(ui, &pal, icon::CLOSE, &format!("Remove label \"{}\"", l.name)) {
                    self.acts.push(Act::Modify { ids: ids.clone(), add: vec![], remove: vec![l.id], toast: Some(crate::top::relabelled(n, "removed from", &l.name)), drop: true, undo: true });
                }
                menu_line(ui);
            }
            // (only what would change something)
            let seen = self.seen_of(&ids);
            let (all, any) = (|l: &str| seen.iter().all(|id| self.any_has(std::slice::from_ref(id), l)), |l: &str| self.any_has(seen, l));
            let (all_important, important, all_starred, starred) = (all(IMPORTANT), any(IMPORTANT), all(STARRED), any(STARRED));
            if !all_important && menu_item(ui, &pal, icon::IMPORTANT, "Mark as important") {
                self.acts.push(Act::important(ids.clone(), true));
            }
            if important && menu_item(ui, &pal, icon::IMPORTANT_FILL, "Mark as not important") {
                self.acts.push(Act::important(ids.clone(), false));
            }
            if !all_starred && menu_item(ui, &pal, icon::STAR, "Add star") {
                self.acts.push(Act::Star(ids.clone(), true));
            }
            if starred && menu_item(ui, &pal, icon::STAR_FILL, "Remove star") {
                self.acts.push(Act::Star(ids.clone(), false));
            }
            menu_line(ui);
            if menu_item(ui, &pal, icon::FILTER, if n == 1 { "Filter messages like this" } else { "Filter messages like these" }) {
                self.filter_like(&ids);
            }
            let muted = !ids.is_empty() && self.seen_of(&ids).iter().all(|id| self.muted(id));
            if menu_item(ui, &pal, icon::MUTE, if muted { "Unmute" } else { "Mute" }) {
                self.acts.push(Act::Mute(ids.clone(), !muted));
            }
            if menu_item(ui, &pal, icon::FORWARD_FILE, "Forward as attachment") {
                self.acts.push(Act::ForwardAsFile(ids.clone()));
            }
            if n == 1 && self.open.is_some() && menu_item(ui, &pal, icon::PRINT, "Print all") {
                self.acts.push(Act::Print(ids[0].clone()));
            }
        });
    }

    /// A conversation's right-click menu: for all the checked ones, if it's one of them.
    fn row_menu(&mut self, ui: &mut egui::Ui, t: &ThreadSummary) {
        let pal = self.pal;
        menu_rows(ui, 240.0);
        let ids = if self.selected.contains(&t.id) { self.targets() } else { vec![t.id.clone()] };
        let one = ids.len() == 1;
        let here = ui.input(|i| i.pointer.interact_pos());
        let is = |l: &str| self.folder == Folder::Label(l.into());
        let (drafts, timed, trash, spam, snoozed) = (is(DRAFT), is(SCHEDULED), is(TRASH), is(SPAM), is(SNOOZED));
        if drafts {
            if menu_item(ui, &pal, icon::DELETE, if one { "Discard draft" } else { "Discard drafts" }) {
                self.acts.push(Act::DiscardDrafts(ids.clone()));
            }
        } else if timed {
            if menu_item(ui, &pal, icon::CANCEL_SEND, "Cancel send") {
                self.acts.push(Act::CancelSends(ids.clone()));
            }
        } else {
            for (name, ic, kind) in [("Reply", icon::REPLY, Kind::Reply), ("Reply to all", icon::REPLY_ALL, Kind::ReplyAll), ("Forward", icon::FORWARD, Kind::Forward)] {
                if one && menu_item(ui, &pal, ic, name) {
                    self.acts.push(Act::OpenReply(t.id.clone(), kind));
                }
            }
            if menu_item(ui, &pal, icon::FORWARD_FILE, "Forward as attachment") {
                self.acts.push(Act::ForwardAsFile(ids.clone()));
            }
            menu_line(ui);
            if trash {
                if menu_item(ui, &pal, icon::TO_INBOX, "Move to Inbox") {
                    self.acts.push(Act::Untrash(ids.clone()));
                }
            } else if spam {
                if menu_item(ui, &pal, icon::TO_INBOX, "Not spam") {
                    self.not_spam(ids.clone());
                }
            } else if self.any_has(self.seen_of(&ids), INBOX) && menu_item(ui, &pal, icon::ARCHIVE, "Archive") {
                self.acts.push(Act::Archive(ids.clone()));
            }
            if trash || spam {
                if menu_item(ui, &pal, icon::DELETE_FOREVER, "Delete forever") {
                    self.acts.push(Act::DeleteForever(ids.clone()));
                }
            } else if menu_item(ui, &pal, icon::DELETE, "Delete") {
                self.acts.push(Act::Trash(ids.clone()));
            }
            let unread = self.any_has(self.seen_of(&ids), UNREAD);
            if menu_item(ui, &pal, if unread { icon::READ } else { icon::UNREAD }, if unread { "Mark as read" } else { "Mark as unread" }) {
                self.acts.push(Act::unread(ids.clone(), !unread));
            }
            if snoozed {
                if menu_item(ui, &pal, icon::CLOCK, "Unsnooze") {
                    self.acts.push(Act::Unsnooze(ids.clone()));
                }
            } else if !trash && !spam && menu_item(ui, &pal, icon::CLOCK, "Snooze") {
                self.open_menu(Popup::Snooze { ids: ids.clone(), pick: None }, here);
            }
        }
        menu_line(ui);
        if menu_item(ui, &pal, icon::MOVE, "Move to") {
            self.open_menu(Popup::labels(ids.clone(), true), here);
        }
        if menu_item(ui, &pal, icon::LABEL, "Label as") {
            self.open_menu(Popup::labels(ids.clone(), false), here);
        }
        let muted = self.seen_of(&ids).iter().all(|x| self.muted(x));
        if menu_item(ui, &pal, icon::MUTE, if muted { "Unmute" } else { "Mute" }) {
            self.acts.push(Act::Mute(ids.clone(), !muted));
        }
        // whoever it's from; in one's own mail, who it's to
        let me = self.accts.get(self.owner(&t.id)).map(|a| a.info.email.clone()).unwrap_or_default();
        let other = t.messages.iter().rev().find(|m| !m.from_email.eq_ignore_ascii_case(&me));
        if let Some(m) = other.filter(|_| one) {
            menu_line(ui);
            let who = if m.from_name.is_empty() { &m.from_email } else { &m.from_name };
            if menu_item(ui, &pal, icon::SEARCH, &format!("Find emails from {who}")) {
                self.acts.push(Act::Search(format!("from:{}", m.from_email)));
            }
        }
    }

    pub(crate) fn not_spam(&mut self, ids: Vec<String>) {
        let text = if ids.len() == 1 { "Conversation moved to Inbox.".to_string() } else { format!("{} conversations moved to Inbox.", thousands(ids.len() as u32)) };
        self.acts.push(Act::Modify { ids, add: vec![INBOX.into()], remove: vec![SPAM.into()], toast: Some(text), drop: true, undo: true });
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
            if lit(&resp) && !on {
                ui.painter().rect_filled(r, 0.0, pal.hover);
            }
            let fg = if on { color } else { pal.dim };
            let show_new = k > 0 && *n > 0;
            let ny = if show_new && !names.is_empty() { r.center().y - 8.0 } else { r.center().y };
            let g = crate::bidi::no_wrap(ui.painter(), name.to_string(), if on { bold(14.0) } else { font(14.0) }, fg);
            let gw = g.size().x;
            // (narrow: the name alone)
            if tw < 150.0 {
                ui.painter().galley(pos2(r.center().x - gw / 2.0, r.center().y - g.size().y / 2.0), g, fg);
                if show_new {
                    ui.painter().circle_filled(pos2(r.center().x + gw / 2.0 + 7.0, r.center().y - 6.0), 3.5, color);
                }
                if on {
                    let ur = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 3.0), pos2(r.right() - 8.0, r.bottom()));
                    ui.painter().rect_filled(ur, CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, color);
                }
                if resp.clicked() {
                    self.acts.push(Act::Go(if k == 0 { Folder::Inbox } else { Folder::Tab(id.clone()) }));
                }
                continue;
            }
            crate::bidi::text(ui.painter(), pos2(r.left() + 30.0, r.center().y), Align2::CENTER_CENTER, ic, icon_font(18.0), fg);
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
    fn row_ui(&mut self, ui: &mut egui::Ui, i: usize, t: &ThreadSummary, line_h: f32, h: f32, files: &RowClips, me: &str, labels: &HashMap<String, Label>, narrow: bool, owner: Option<usize>) {
        let pal = self.pal;
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        let unread = t.unread();
        let selected = self.selected.contains(&t.id);
        let open = self.open.as_deref() == Some(t.id.as_str());
        // (in the frame of a click egui calls only what's clicked hovered: the row's own buttons would be
        // gone before they get theirs)
        let hovered = resp.hovered() || resp.context_menu_opened() || resp.contains_pointer() && ui.input(|i| i.pointer.any_click());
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
        // (the files' names are under the line with everything else)
        let compact = self.s.density == Density::Compact;
        let cy = r.top() + if narrow { if compact { 16.0 } else { 20.0 } } else { line_h / 2.0 };
        let named = h > line_h;
        let mut x = r.left() + 12.0;
        // the place to take hold of it (all of it can be dragged)
        if hovered {
            ui.painter().text(pos2(r.left() + 7.0, cy), Align2::CENTER_CENTER, icon::DRAG, icon_font(13.0), pal.faint);
        }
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
            self.acts.push(Act::Star(vec![t.id.clone()], !starred));
        }
        x += 32.0;
        // importance marker (Settings → Importance markers)
        if self.s.importance_markers {
            let important = t.important();
            let ir = Rect::from_center_size(pos2(x + 12.0, cy), vec2(28.0, 28.0));
            let ir_resp = ui.interact(ir, Id::new(("imp", &t.id)), Sense::click()).tip(if important { "Important because of your interactions" } else { "Click to teach Gmail this conversation is important." });
            draw_marker(ui, ir.center(), important, ir_resp.hovered(), &pal);
            if ir_resp.clicked() {
                self.acts.push(Act::important(vec![t.id.clone()], !important));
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
        let left = x;
        let show_actions = hovered && self.s.hover_actions;
        let sender_w = if narrow { (r.right() - x - if show_actions { 172.0 } else { 112.0 }).max(60.0) } else { 168.0 };
        let (parts, n, draft) = if matches!(&self.folder, Folder::Label(l) if l == SENT || l == SCHEDULED) {
            // Sent and Scheduled show who it goes to
            let to = t.messages.last().map(|m| m.to.clone()).unwrap_or_default();
            let names: Vec<String> = crate::mime::parse_addresses(&to).iter().map(|a| short_name(&a.name, &a.email)).collect();
            (vec![(format!("To: {}", names.join(", ")), false)], t.messages.len(), false)
        } else {
            let (parts, mut n, mut draft) = t.senders(me);
            // an answer that's being written, and that Gmail doesn't have yet
            if self.composes.iter().any(|c| c.from.email == me && c.thread.as_ref() == Some(&t.id) && !c.untouched() && !t.messages.iter().any(|m| c.draft.is_message(&m.id))) {
                (n, draft) = (n + 1, true);
            }
            (parts, n, draft)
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
        let acct_email = self.accts.get(owner.unwrap_or(self.cur)).map(|a| a.info.email.clone()).unwrap_or_default();
        let snoozed = self.local.snooze_of(&acct_email, &t.id).map(|s| s.until);
        let scheduled = self.local.scheduled.iter().find(|s| s.acct == acct_email && (s.thread == t.id || s.draft == t.id)).map(|s| s.at);
        let muted = self.local.is_muted(&acct_email, &t.id);
        let when_shown = match &self.folder {
            Folder::Label(l) if l == SNOOZED => snoozed,
            Folder::Label(l) if l == SCHEDULED || l == DRAFT => scheduled,
            _ => None,
        };
        if show_actions {
            let mut ax = right - 16.0;
            let mut acts: Vec<(&str, &str, u8)> = vec![];
            let is = |l: &str| self.folder == Folder::Label(l.into());
            if is(DRAFT) {
                acts.push((icon::DELETE, "Discard draft", 1));
            } else if is(SCHEDULED) {
                acts.push((icon::CANCEL_SEND, "Cancel send", 1));
            } else {
                if t.has(INBOX) && !self.folder.is_trash_or_spam() {
                    acts.push((icon::ARCHIVE, "Archive", 0));
                }
                acts.push((icon::DELETE, if self.folder.is_trash_or_spam() { "Delete forever" } else { "Delete" }, 1));
                acts.push((if unread { icon::READ } else { icon::UNREAD }, if unread { "Mark as read" } else { "Mark as unread" }, 2));
                if !self.folder.is_trash_or_spam() {
                    acts.push((icon::CLOCK, "Snooze", 3));
                }
            }
            for (ic, tip, k) in acts.into_iter().rev() {
                let ar = Rect::from_center_size(pos2(ax, cy), vec2(34.0, 34.0));
                if icon_at(ui, ar, Id::new(("ra", &t.id, k)), ic, tip, 15.0, pal.dim, pal.hover).clicked() {
                    let ids = vec![t.id.clone()];
                    match k {
                        0 => self.acts.push(Act::Archive(ids)),
                        1 if self.folder.is_trash_or_spam() => self.acts.push(Act::DeleteForever(ids)),
                        1 => self.acts.push(Act::Trash(ids)),
                        3 => self.open_menu(Popup::Snooze { ids, pick: None }, Some(ar.left_bottom())),
                        _ => self.acts.push(Act::unread(ids, !unread)),
                    }
                }
                ax -= 38.0;
            }
        } else if let Some(at) = when_shown {
            // Snoozed and Scheduled show when it comes back / goes, like Gmail
            let orange = if pal.dark { hex(0xfdd663) } else { hex(0xb06000) };
            let r2 = crate::bidi::text(ui.painter(), pos2(right, cy), Align2::RIGHT_CENTER, crate::more::short_when(at), bold(12.0), orange);
            crate::bidi::text(ui.painter(), pos2(r2.left() - 6.0, cy), Align2::RIGHT_CENTER, icon::CLOCK, icon_font(12.0), orange);
        } else {
            let d = list_date(t.date());
            crate::bidi::text(ui.painter(), pos2(right, cy), Align2::RIGHT_CENTER, d, if unread { bold(12.0) } else { font(12.0) }, if unread { pal.text } else { pal.dim });
            // an invitation, or files
            if files.event || files.file && !named {
                let (ic, size) = if files.event { (icon::EVENT, 13.5) } else { (icon::ATTACH, 13.0) };
                crate::bidi::text(ui.painter(), pos2(right - 62.0, cy), Align2::RIGHT_CENTER, ic, icon_font(size), pal.faint);
            }
        }
        // subject and snippet (with label chips first)
        let end = right - if show_actions { 168.0 } else if when_shown.is_some() { date_w + 20.0 } else { date_w };
        if named {
            if let Some((msg, name)) = crate::clips::chips_ui(ui, &pal, &t.id, files, x, right - date_w, r.top() + line_h - 1.0, fill) {
                self.acts.push(Act::OpenClip { thread: t.id.clone(), msg, name });
            }
        }
        // (beside an open conversation it's the next line, all of it)
        let (mut cx, line_y, end) = if narrow { (left, cy + 20.0, right + 8.0) } else { (x, cy, end) };
        {
            let user_labels: Vec<&Label> = t.labels().iter().filter_map(|id| labels.get(id)).filter(|l| !l.system && !l.not_on_rows && self.folder != Folder::Label(l.id.clone())).collect();
            let inbox_chip = self.s.inbox_chip && (matches!(self.folder, Folder::All | Folder::Label(_)) || self.folder.searched().is_some()) && t.has(INBOX) && !self.folder.is_inbox();
            if inbox_chip && cx + 60.0 < end {
                let g = crate::bidi::no_wrap(ui.painter(), "Inbox", font(12.0), pal.dim);
                let cr = Rect::from_min_size(pos2(cx, line_y - 9.0), vec2(g.size().x + 10.0, 18.0));
                ui.painter().rect_filled(cr, CornerRadius::same(4), pal.chip);
                ui.painter().galley(pos2(cr.left() + 5.0, cr.center().y - g.size().y / 2.0), g, pal.dim);
                cx = cr.right() + 6.0;
            }
            let mut marks: Vec<&str> = vec![];
            if snoozed.is_some() && !matches!(&self.folder, Folder::Label(l) if l == SNOOZED) {
                marks.push("Snoozed");
            }
            if scheduled.is_some() && !matches!(&self.folder, Folder::Label(l) if l == SCHEDULED) {
                marks.push("Scheduled");
            }
            if muted {
                marks.push("Muted");
            }
            for m in marks {
                let g = crate::bidi::no_wrap(ui.painter(), m, font(12.0), pal.dim);
                if cx + g.size().x + 20.0 > end {
                    break;
                }
                let cr = Rect::from_min_size(pos2(cx, line_y - 9.0), vec2(g.size().x + 10.0, 18.0));
                ui.painter().rect_filled(cr, CornerRadius::same(4), pal.chip);
                ui.painter().galley(pos2(cr.left() + 5.0, cr.center().y - g.size().y / 2.0), g, pal.dim);
                cx = cr.right() + 6.0;
            }
            for l in user_labels.iter().take(3) {
                let (bg, fg) = label_colors(l, &pal);
                // with the labels it's in, as far as there's room
                let whole = crate::bidi::no_wrap(ui.painter(), l.name.as_str(), font(12.0), fg);
                let g = match l.name.rsplit_once('/') {
                    Some((_, last)) if whole.size().x > 170.0 => crate::bidi::truncated(ui.painter(), &format!("…/{last}"), font(12.0), fg, 170.0),
                    _ if whole.size().x > 170.0 => crate::bidi::truncated(ui.painter(), &l.name, font(12.0), fg, 170.0),
                    _ => whole,
                };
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
                let snippet = self.s.show_snippets && !t.snippet.is_empty();
                if snippet && (!narrow || compact) {
                    job.append(" - ", 0.0, egui::TextFormat::simple(font(14.0), pal.dim));
                    job.append(&t.snippet, 0.0, egui::TextFormat::simple(font(14.0), pal.dim));
                }
                job.wrap = egui::text::TextWrapping::truncate_at_width(avail);
                let g = crate::bidi::layout(ui.painter(), job);
                ui.painter().galley(pos2(cx, line_y - g.size().y / 2.0), g, pal.text);
                if snippet && narrow && !compact {
                    let g = crate::bidi::truncated(ui.painter(), &t.snippet, font(14.0), pal.dim, end - left - 8.0);
                    ui.painter().galley(pos2(left, line_y + 20.0 - g.size().y / 2.0), g, pal.dim);
                }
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
        resp.context_menu(|ui| self.row_menu(ui, t));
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
