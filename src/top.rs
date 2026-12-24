//! The frame of the window: the top bar (menu, logo, search, settings, accounts), the account
//! switcher, the welcome screen, toasts and small dialogs.

use crate::app::{Act, App, Page, Popup};
use crate::bidi::Tip;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::{bold, font, hex, icon, icon_font};
use crate::widgets::{avatar, hline, icon_btn, pill, thousands};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, RichText, Sense, Stroke, vec2};
use std::collections::HashMap;

#[derive(Default, Clone)]
pub struct Advanced {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub words: String,
    pub without: String,
    pub attachment: bool,
}

impl Advanced {
    fn query(&self) -> String {
        let mut q = vec![];
        let quote = |s: &str| if s.contains(' ') { format!("({s})") } else { s.to_string() };
        if !self.from.trim().is_empty() {
            q.push(format!("from:{}", quote(self.from.trim())));
        }
        if !self.to.trim().is_empty() {
            q.push(format!("to:{}", quote(self.to.trim())));
        }
        if !self.subject.trim().is_empty() {
            q.push(format!("subject:{}", quote(self.subject.trim())));
        }
        if !self.words.trim().is_empty() {
            q.push(self.words.trim().to_string());
        }
        if !self.without.trim().is_empty() {
            q.push(format!("-{{{}}}", self.without.trim()));
        }
        if self.attachment {
            q.push("has:attachment".into());
        }
        q.join(" ")
    }
}

impl App {
    pub fn main_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        egui::Panel::top("top")
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 8, right: 12, top: 8, bottom: 8 }))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.top_bar(ui));

        let collapsed = self.s.sidebar_collapsed;
        egui::Panel::left("nav")
            .exact_size(if collapsed { 72.0 } else { 256.0 })
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 8, right: 0, top: 0, bottom: 8 }))
            .show(ui, |ui| self.nav_ui(ui));

        egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 0, right: 16, top: 0, bottom: 16 })).show(ui, |ui| {
            Frame::new().fill(pal.panel).corner_radius(CornerRadius::same(16)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                // RustCord-style page motion: switching account, folder or settings fades the page
                // in rising; the next/previous page and opening/closing a thread slide it sideways
                let view = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    if !self.folder.is_unified() {
                        self.acct().map(|a| a.info.email.clone()).hash(&mut h);
                    }
                    format!("{:?}", self.folder).hash(&mut h);
                    (self.page == Page::Settings).hash(&mut h);
                    h.finish() as u32
                };
                let page_no = self.list().map_or(0, |l| l.page) as i64;
                let period = page_no * 2 + i64::from(!self.s.reading_pane && self.open.is_some());
                crate::anim::page(ui, view, period, |ui| {
                    if let Some(e) = self.acct().and_then(|a| a.error.clone()) {
                        self.account_banner(ui, &e);
                    }
                    if self.page == Page::Settings {
                        self.settings_ui(ui);
                    } else if self.s.reading_pane && self.open.is_some() {
                        let w = ui.available_width();
                        let lw = (w * 0.42).clamp(360.0, 640.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui_with_layout(vec2(lw, ui.available_height()), Layout::top_down(Align::Min), |ui| {
                                ui.set_width(lw);
                                self.list_ui(ui, true);
                            });
                            let r = ui.available_rect_before_wrap();
                            ui.painter().vline(r.left(), r.y_range(), Stroke::new(1.0, pal.line));
                            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Min), |ui| {
                                self.reader_ui(ui);
                            });
                        });
                    } else if self.open.is_some() {
                        self.reader_ui(ui);
                    } else {
                        self.list_ui(ui, false);
                    }
                });
            });
        });
        if self.account_menu {
            self.account_menu_ui(&ctx);
        }
        if self.adv.is_some() {
            self.advanced_ui(&ctx);
        }
        self.compose_windows(&ctx);
        // link target at the bottom left, as a browser shows it
        if let Some(l) = self.hover_link.clone() {
            egui::Area::new(Id::new("statuslink")).anchor(Align2::LEFT_BOTTOM, vec2(0.0, 0.0)).order(egui::Order::Tooltip).interactable(false).show(&ctx, |ui| {
                Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.line)).inner_margin(Margin::symmetric(6, 2)).show(ui, |ui| {
                    let s: String = l.chars().take(120).collect();
                    ui.label(crate::bidi::wt(ui, RichText::new(s).size(12.0).color(pal.dim)));
                });
            });
        }
    }

    fn account_banner(&mut self, ui: &mut egui::Ui, e: &str) {
        let pal = self.pal;
        let reauth = e == crate::auth::REAUTH || e.contains("invalid_grant");
        let api_off = e == crate::api::API_OFF;
        Frame::new().fill(if pal.dark { hex(0x41331c) } else { hex(0xfef7e0) }).corner_radius(CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 }).inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::INFO).font(icon_font(16.0)).color(pal.dim));
                let text = if reauth { format!("{}: please sign in again.", self.me()) } else { e.to_string() };
                ui.label(crate::bidi::wt(ui, RichText::new(text).color(pal.text)));
                if reauth && ui.button("Sign in").clicked() {
                    self.acts.push(Act::SignIn);
                }
                if api_off {
                    if ui.button("Enable the Gmail API").clicked() {
                        if let Some(c) = &self.client {
                            crate::sys::launch(crate::api::enable_url(c));
                        }
                    }
                    if ui.button("Try again").clicked() {
                        if let Some(a) = self.acct_mut() {
                            a.error = None;
                        }
                        self.acts.push(Act::Refresh);
                    }
                }
            });
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_btn(ui, icon::MENU, "Main menu", 18.0, pal.dim).clicked() {
                self.s.sidebar_collapsed = !self.s.sidebar_collapsed;
                self.s.save();
            }
            ui.add_space(4.0);
            // logo
            let (r, resp) = ui.allocate_exact_size(vec2(if self.s.sidebar_collapsed { 40.0 } else { 120.0 }, 40.0), Sense::click());
            let ir = egui::Rect::from_center_size(egui::pos2(r.left() + 18.0, r.center().y), vec2(32.0, 32.0));
            logo(ui, ir);
            if !self.s.sidebar_collapsed {
                crate::bidi::text(ui.painter(), egui::pos2(ir.right() + 8.0, r.center().y), Align2::LEFT_CENTER, "gmail-rs", font(22.0), pal.dim);
            }
            if resp.clicked() {
                self.acts.push(Act::Go(crate::mail::HOME));
            }
            let left_used = if self.s.sidebar_collapsed { 120.0 } else { 196.0 };
            ui.add_space((left_used - (ui.min_rect().width())).max(0.0) + 52.0);
            // search
            // the right side: settings, the other accounts' avatars, "+N", the signed-in account
            let others = self.accts.len().saturating_sub(1);
            // every account gets an avatar: the search box gives up room first, then the name
            // next to the signed-in avatar, then the avatars get smaller; "+N" only as a last resort
            let avail = ui.available_width();
            let (fixed, search_min) = (76.0, 280.0);
            let room = |chip: f32| avail - search_min - fixed - chip;
            let mut wide = true;
            let mut chip_w = 236.0;
            let mut slot = 44.0f32;
            if room(chip_w) < others as f32 * slot {
                wide = false;
                chip_w = 56.0;
            }
            if room(chip_w) < others as f32 * slot && others > 0 {
                slot = (room(chip_w) / others as f32).floor().clamp(32.0, 44.0);
            }
            let mut shown = others;
            if room(chip_w) < others as f32 * slot {
                shown = ((room(chip_w) - 48.0) / slot).floor().max(1.0) as usize;
                shown = shown.min(others);
            }
            let more = others - shown;
            let right_w = fixed + chip_w + shown as f32 * slot + if more > 0 { 48.0 } else { 0.0 };
            let sw = (ui.available_width() - right_w).clamp(200.0, 720.0);
            let id = Id::new("search_box");
            let focused = ui.memory(|m| m.has_focus(id));
            let (sr, _) = ui.allocate_exact_size(vec2(sw, 48.0), Sense::hover());
            ui.painter().rect_filled(sr, CornerRadius::same(24), if focused { pal.search_focus } else { pal.search });
            if focused {
                ui.painter().rect_stroke(sr, CornerRadius::same(24), Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sr.shrink2(vec2(6.0, 4.0))).layout(Layout::left_to_right(Align::Center)));
            if icon_btn(&mut child, icon::SEARCH, "Search", 16.0, pal.dim).clicked() {
                let q = self.search.clone();
                self.acts.push(Act::Search(q));
            }
            let tw = child.available_width() - 48.0;
            // the list under the box: ↓ ↑ pick a row (taken before the box sees them), Enter searches it
            let items = if focused || self.search_menu { self.search_items() } else { vec![] };
            let mut picked: Option<String> = None;
            if focused && !items.is_empty() {
                use egui::{Key, Modifiers};
                let n = items.len();
                child.input_mut(|i| {
                    if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        self.search_pick = Some(self.search_pick.map_or(0, |p| (p + 1).min(n - 1)));
                    }
                    if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        self.search_pick = self.search_pick.and_then(|p| p.checked_sub(1));
                    }
                    if let Some(p) = self.search_pick.filter(|p| *p < n) {
                        if i.consume_key(Modifiers::NONE, Key::Enter) {
                            picked = Some(items[p].3.clone());
                        }
                    }
                });
            }
            let te = crate::bidi::text_edit(&mut child, &mut self.search, font(16.0), false, "search", |t| t.id(id).frame(egui::Frame::NONE).hint_text(if self.folder.is_unified() { "Search mail in all accounts" } else { "Search mail" }).desired_width(tw).margin(Margin::symmetric(4, 6)));
            if self.focus_search {
                self.focus_search = false;
                te.request_focus();
            }
            if te.changed() {
                self.search_pick = None;
            }
            if te.lost_focus() && child.input(|i| i.key_pressed(egui::Key::Enter)) {
                let q = self.search.clone();
                self.acts.push(Act::Search(q));
            }
            // shown while the box has focus, and while a click on the list is under way
            let over = self.search_menu_rect.is_some_and(|r| child.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p)) && (i.pointer.any_down() || i.pointer.any_released())));
            self.search_menu = (focused || te.has_focus() || over && self.search_menu) && !items.is_empty();
            if self.search_menu {
                if let Some(q) = self.search_menu_ui(ui.ctx(), sr, &items) {
                    picked = Some(q);
                }
            } else {
                self.search_menu_rect = None;
            }
            if let Some(q) = picked {
                self.search = q.clone();
                self.acts.push(Act::Search(q));
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            if !self.search.is_empty() && self.folder.searched().is_some() {
                if icon_btn(&mut child, icon::CLOSE, "Clear search", 12.0, pal.dim).clicked() {
                    self.search.clear();
                    self.acts.push(Act::Go(if self.folder.is_unified() { Folder::Unified(String::new()) } else { crate::mail::HOME }));
                }
            } else if icon_btn(&mut child, icon::FILTER, "Show search options", 16.0, pal.dim).clicked() {
                self.adv = if self.adv.is_some() { None } else { Some(Advanced { words: self.search.clone(), ..Default::default() }) };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // the signed-in account: avatar with a ring, name and address; opens the switcher
                if let Some(a) = self.accts.get(self.cur) {
                    let info = a.info.clone();
                    let (r, resp) = ui.allocate_exact_size(vec2(chip_w, 46.0), Sense::click());
                    let open = self.account_menu;
                    let bg = if resp.hovered() || open { pal.hover } else if wide { pal.search } else { Color32::TRANSPARENT };
                    ui.painter().rect_filled(r, CornerRadius::same(23), bg);
                    let ar = egui::Rect::from_center_size(egui::pos2(r.left() + 23.0, r.center().y), vec2(36.0, 36.0));
                    ui.painter().circle_stroke(ar.center(), 20.5, Stroke::new(2.5, pal.accent));
                    avatar(ui, &mut self.images, ar, &info.name, &info.email, &info.picture);
                    if wide {
                        let tx = ar.right() + 10.0;
                        let tw = r.right() - 30.0 - tx;
                        let name = if info.name.is_empty() { info.email.clone() } else { info.name.clone() };
                        let g = crate::bidi::truncated(ui.painter(), &name, bold(13.0), pal.text, tw);
                        ui.painter().galley(egui::pos2(tx, r.center().y - 1.0 - g.size().y), g, pal.text);
                        let g = crate::bidi::truncated(ui.painter(), &info.email, font(12.0), pal.dim, tw);
                        ui.painter().galley(egui::pos2(tx, r.center().y + 1.0), g, pal.dim);
                        crate::bidi::text(ui.painter(), egui::pos2(r.right() - 16.0, r.center().y), Align2::CENTER_CENTER, if open { icon::UP } else { icon::DOWN }, icon_font(11.0), pal.dim);
                    } else {
                        // a small caret on the avatar so it reads as a menu
                        let c = egui::pos2(ar.right() + 3.0, ar.bottom() - 1.0);
                        ui.painter().circle_filled(c, 8.0, pal.panel);
                        crate::bidi::text(ui.painter(), c, Align2::CENTER_CENTER, icon::DOWN, icon_font(8.0), pal.dim);
                    }
                    let resp = resp.tip(format!("Signed in as {}\n{}\nClick to see all {} accounts", info.name, info.email, self.accts.len()));
                    if resp.clicked() {
                        self.account_menu = !self.account_menu;
                        self.account_menu_frame = ui.ctx().cumulative_frame_nr();
                    }
                }
                // accounts that don't fit: "+N" opens the full list
                if more > 0 {
                    let (r, resp) = ui.allocate_exact_size(vec2(42.0, 46.0), Sense::click());
                    let c = r.center();
                    ui.painter().circle_filled(c, 18.0, if resp.hovered() { pal.hover } else { pal.search });
                    ui.painter().circle_stroke(c, 18.0, Stroke::new(1.0, pal.line));
                    crate::bidi::text(ui.painter(), c, Align2::CENTER_CENTER, format!("+{more}"), bold(13.0), pal.text);
                    let hidden: Vec<String> = self.accts.iter().enumerate().filter(|(i, _)| *i != self.cur).skip(shown).map(|(_, a)| a.info.email.clone()).collect();
                    if resp.tip(format!("{more} more accounts:\n{}", hidden.join("\n"))).clicked() {
                        self.account_menu = !self.account_menu;
                        self.account_menu_frame = ui.ctx().cumulative_frame_nr();
                    }
                }
                // the other accounts, one click away, with their unread counts
                let mut others: Vec<(usize, crate::config::AccountInfo, u32)> = self.accts.iter().enumerate().filter(|(i, _)| *i != self.cur).map(|(i, a)| (i, a.info.clone(), a.unread)).collect();
                others.truncate(shown);
                for (i, info, unread) in others.into_iter().rev() {
                    let (r, resp) = ui.allocate_exact_size(vec2(slot - 6.0, 46.0), Sense::click());
                    let d = slot - 8.0;
                    let ar = egui::Rect::from_center_size(r.center(), vec2(d, d));
                    if resp.hovered() {
                        ui.painter().circle_filled(r.center(), d / 2.0 + 3.0, pal.hover);
                    }
                    avatar(ui, &mut self.images, ar, &info.name, &info.email, &info.picture);
                    if unread > 0 {
                        // Gmail-style count in the corner, small enough to leave the face visible
                        let txt = if unread > 99 { "99+".to_string() } else { unread.to_string() };
                        let g = crate::bidi::no_wrap(ui.painter(), txt, bold(9.0), Color32::WHITE);
                        let bw = (g.size().x + 6.0).max(14.0);
                        let br = egui::Rect::from_min_size(egui::pos2(ar.right() - bw + 6.0, ar.top() - 5.0), vec2(bw, 14.0));
                        ui.painter().rect_filled(br.expand(1.5), CornerRadius::same(9), pal.bg);
                        ui.painter().rect_filled(br, CornerRadius::same(7), pal.red);
                        ui.painter().galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
                    }
                    let n = i + 1;
                    let key = if n <= 9 { format!(" · Ctrl+{n}") } else { String::new() };
                    if resp.tip(format!("Switch to {}\n{}\n{} unread{key}", info.name, info.email, thousands(unread))).clicked() {
                        self.acts.push(Act::Switch(i));
                    }
                }
                ui.add_space(6.0);
                if icon_btn(ui, icon::SETTINGS, "Settings", 18.0, pal.dim).clicked() {
                    if self.page == Page::Settings {
                        self.page = Page::Mail;
                    } else {
                        self.acts.push(Act::Settings);
                    }
                }
            });
        });
    }

    /// Rows for the list under the search box: (0 = recent search / 1 = person, text, address,
    /// what to search for).
    fn search_items(&self) -> Vec<(u8, String, String, String)> {
        let q = self.search.trim().to_lowercase();
        let mut out = vec![];
        let max_recent = if q.is_empty() { 8 } else { 3 };
        for r in &self.s.recent_searches {
            let low = r.to_lowercase();
            if (q.is_empty() || low.contains(&q) && low != q) && out.len() < max_recent {
                out.push((0, r.clone(), String::new(), r.clone()));
            }
        }
        // people whose mail you have, by name or address (every account's in the combined inbox)
        if q.chars().count() >= 2 && !q.contains(':') {
            let mut people: Vec<(u8, &Address)> = vec![];
            for (i, a) in self.accts.iter().enumerate() {
                if i != self.cur && !self.folder.is_unified() {
                    continue;
                }
                for c in &a.contacts {
                    let (n, e) = (c.name.to_lowercase(), c.email.to_lowercase());
                    if !(n.contains(&q) || e.contains(&q)) || people.iter().any(|p| p.1.email.eq_ignore_ascii_case(&c.email)) {
                        continue;
                    }
                    let starts = e.starts_with(&q) || n.split_whitespace().any(|w| w.starts_with(&q));
                    people.push((u8::from(!starts), c));
                }
            }
            people.sort_by_key(|p| p.0);
            for (_, c) in people.into_iter().take(5) {
                let name = if c.name.is_empty() { c.email.clone() } else { c.name.clone() };
                out.push((1, name, c.email.clone(), format!("from:{}", c.email)));
            }
        }
        out
    }

    /// The list under the search box; returns what was clicked.
    fn search_menu_ui(&mut self, ctx: &egui::Context, sr: egui::Rect, items: &[(u8, String, String, String)]) -> Option<String> {
        let pal = self.pal;
        let mut picked = None;
        let mut forget: Option<String> = None;
        let resp = egui::Area::new(Id::new("search_menu")).fixed_pos(sr.left_bottom() + vec2(0.0, 4.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::new().fill(pal.search_focus).corner_radius(16.0).shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(70) }).inner_margin(Margin::symmetric(0, 8)).show(ui, |ui| {
                ui.set_width(sr.width());
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut was = None;
                for (k, (kind, text, sub, query)) in items.iter().enumerate() {
                    if was == Some(0) && *kind == 1 {
                        hline(ui, pal.line);
                    }
                    was = Some(*kind);
                    let (r, resp) = ui.allocate_exact_size(vec2(sr.width(), if *kind == 1 { 44.0 } else { 36.0 }), Sense::click());
                    let on = resp.hovered() || self.search_pick == Some(k);
                    if on {
                        ui.painter().rect_filled(r, 0.0, pal.hover);
                    }
                    let ic = if *kind == 0 { icon::CLOCK } else { icon::PERSON };
                    crate::bidi::text(ui.painter(), egui::pos2(r.left() + 28.0, r.center().y), Align2::CENTER_CENTER, ic, icon_font(15.0), pal.dim);
                    let tw = r.width() - 100.0;
                    if *kind == 0 {
                        let g = crate::bidi::truncated(ui.painter(), text, font(14.0), pal.text, tw);
                        ui.painter().galley(egui::pos2(r.left() + 56.0, r.center().y - g.size().y / 2.0), g, pal.text);
                    } else {
                        let g = crate::bidi::truncated(ui.painter(), text, bold(14.0), pal.text, tw);
                        ui.painter().galley(egui::pos2(r.left() + 56.0, r.center().y - g.size().y - 1.0), g, pal.text);
                        let g = crate::bidi::truncated(ui.painter(), sub, font(12.0), pal.dim, tw);
                        ui.painter().galley(egui::pos2(r.left() + 56.0, r.center().y + 1.0), g, pal.dim);
                    }
                    // a recent search can be taken off the list
                    let mut x_hit = false;
                    if *kind == 0 && on {
                        let xr = egui::Rect::from_center_size(egui::pos2(r.right() - 26.0, r.center().y), vec2(28.0, 28.0));
                        let over = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| xr.contains(p)));
                        if over {
                            ui.painter().circle_filled(xr.center(), 13.0, pal.line);
                        }
                        crate::bidi::text(ui.painter(), xr.center(), Align2::CENTER_CENTER, icon::CLOSE, icon_font(9.0), pal.dim);
                        x_hit = over;
                    }
                    let resp = if x_hit { resp.tip("Remove from recent searches") } else { resp };
                    if resp.clicked() {
                        if x_hit {
                            forget = Some(query.clone());
                        } else {
                            picked = Some(query.clone());
                        }
                    }
                }
            });
        });
        self.search_menu_rect = Some(resp.response.rect);
        if let Some(f) = forget {
            self.s.recent_searches.retain(|r| *r != f);
            if !self.demo {
                self.s.save();
            }
            ctx.memory_mut(|m| m.request_focus(Id::new("search_box")));
        }
        picked
    }

    fn account_menu_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let screen = ctx.content_rect();
        let w = 400.0;
        let pos = egui::pos2(screen.right() - w - 12.0, 72.0);
        let mut close = false;
        let resp = egui::Area::new(Id::new("acctmenu")).fixed_pos(pos).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::new().fill(pal.search).corner_radius(28.0).shadow(egui::epaint::Shadow { offset: [0, 4], blur: 20, spread: 0, color: Color32::from_black_alpha(90) }).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(w - 24.0);
                let Some(cur) = self.accts.get(self.cur) else { return };
                let info = cur.info.clone();
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Signed in as").color(pal.dim).size(12.0));
                    ui.label(crate::bidi::wt(ui, RichText::new(&info.email).color(pal.text).size(14.0)));
                    ui.add_space(10.0);
                    let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                    ui.painter().circle_stroke(r.center(), 39.0, Stroke::new(3.0, pal.accent));
                    avatar(ui, &mut self.images, r, &info.name, &info.email, &info.picture);
                    ui.add_space(8.0);
                    let first = info.name.split_whitespace().next().unwrap_or("").to_string();
                    ui.label(crate::bidi::wt(ui, RichText::new(if first.is_empty() { "Hi!".to_string() } else { format!("Hi, {first}!") }).font(font(22.0)).color(pal.text)));
                    ui.add_space(12.0);
                });
                Frame::new().fill(pal.panel).corner_radius(20.0).inner_margin(Margin::symmetric(0, 6)).show(ui, |ui| {
                    ui.set_width(w - 24.0);
                    let demo = self.demo;
                    let rows: Vec<(usize, crate::config::AccountInfo, u32, bool)> = self.accts.iter().enumerate().filter(|(i, _)| *i != self.cur).map(|(i, a)| (i, a.info.clone(), a.unread, !demo && (a.api.is_none() || a.error.as_deref() == Some(crate::auth::REAUTH)))).collect();
                    if !rows.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(20.0);
                            ui.label(RichText::new(format!("Your other accounts ({})", rows.len())).size(12.0).strong().color(pal.dim));
                        });
                    }
                    // all of them, scrolling when the window is too short to fit them
                    let max_h = (screen.bottom() - pos.y - 400.0).max(160.0);
                    let overflow = rows.len() as f32 * 52.0 > max_h;
                    egui::ScrollArea::vertical().id_salt("acct_rows").scroll_bar_visibility(if overflow { egui::scroll_area::ScrollBarVisibility::AlwaysVisible } else { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded }).max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, info, unread, needs) in rows {
                        let (r, resp) = ui.allocate_exact_size(vec2(w - 24.0, 52.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, pal.hover);
                        }
                        let ar = egui::Rect::from_center_size(egui::pos2(r.left() + 36.0, r.center().y), vec2(32.0, 32.0));
                        avatar(ui, &mut self.images, ar, &info.name, &info.email, &info.picture);
                        crate::bidi::text(ui.painter(), egui::pos2(r.left() + 64.0, r.center().y - 8.0), Align2::LEFT_CENTER, &info.name, bold(14.0), pal.text);
                        crate::bidi::text(ui.painter(), egui::pos2(r.left() + 64.0, r.center().y + 9.0), Align2::LEFT_CENTER, &info.email, font(12.0), pal.dim);
                        let right = if needs { "Signed out".to_string() } else if unread > 0 { thousands(unread) } else { String::new() };
                        crate::bidi::text(ui.painter(), egui::pos2(r.right() - 20.0, r.center().y - 6.0), Align2::RIGHT_CENTER, right, bold(12.0), if needs { pal.red } else { pal.dim });
                        let n = i + 1;
                        if n <= 9 {
                            crate::bidi::text(ui.painter(), egui::pos2(r.right() - 20.0, r.center().y + 12.0), Align2::RIGHT_CENTER, format!("Ctrl+{n}"), font(10.0), pal.faint);
                        }
                        if resp.clicked() {
                            self.acts.push(Act::Switch(i));
                            close = true;
                        }
                    }
                    });
                    hline(ui, pal.line);
                    let (r, resp) = ui.allocate_exact_size(vec2(w - 24.0, 48.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, pal.hover);
                    }
                    ui.painter().circle_stroke(egui::pos2(r.left() + 36.0, r.center().y), 16.0, Stroke::new(1.0, pal.line));
                    crate::bidi::text(ui.painter(), egui::pos2(r.left() + 36.0, r.center().y), Align2::CENTER_CENTER, icon::ADD, icon_font(14.0), pal.accent);
                    crate::bidi::text(ui.painter(), egui::pos2(r.left() + 64.0, r.center().y), Align2::LEFT_CENTER, "Add another account", font(14.0), pal.text);
                    if resp.clicked() {
                        self.acts.push(Act::SignIn);
                        close = true;
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(w - 24.0, 48.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, pal.hover);
                    }
                    crate::bidi::text(ui.painter(), egui::pos2(r.left() + 36.0, r.center().y), Align2::CENTER_CENTER, icon::SIGN_OUT, icon_font(16.0), pal.dim);
                    crate::bidi::text(ui.painter(), egui::pos2(r.left() + 64.0, r.center().y), Align2::LEFT_CENTER, format!("Sign out of {}", info.email), font(14.0), pal.text);
                    if resp.clicked() {
                        let c = self.cur;
                        self.popup = Some(Popup::Confirm { text: format!("Sign out of {}? Its notifications stop too.", info.email), ok: "Sign out".into(), act: Act::SignOut(c) });
                        close = true;
                    }
                });
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Ctrl+1…9 switches accounts").size(12.0).color(pal.faint));
                });
            });
        });
        if close || ctx.cumulative_frame_nr() != self.account_menu_frame && resp.response.clicked_elsewhere() && !ctx.input(|i| i.pointer.any_down()) && ctx.input(|i| i.pointer.any_released()) {
            self.account_menu = false;
        }
    }

    fn advanced_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let Some(mut a) = self.adv.take() else { return };
        let mut keep = true;
        let screen = ctx.content_rect();
        let x = if self.s.sidebar_collapsed { 180.0 } else { 256.0 };
        egui::Area::new(Id::new("adv")).fixed_pos(egui::pos2(x, 60.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::popup(ui.style()).fill(pal.panel).corner_radius(8.0).inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_width((screen.width() - x - 300.0).clamp(400.0, 700.0));
                egui::Grid::new("advg").num_columns(2).spacing(vec2(16.0, 10.0)).show(ui, |ui| {
                    for (label, field) in [("From", &mut a.from), ("To", &mut a.to), ("Subject", &mut a.subject), ("Has the words", &mut a.words), ("Doesn't have", &mut a.without)] {
                        ui.label(crate::bidi::wt(ui, RichText::new(label).color(pal.dim)));
                        ui.add(egui::TextEdit::singleline(field).desired_width(f32::INFINITY));
                        ui.end_row();
                    }
                });
                ui.checkbox(&mut a.attachment, "Has attachment");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill(ui, "Search", None, pal.accent, pal.accent_text).clicked() {
                            let q = a.query();
                            self.search = q.clone();
                            self.acts.push(Act::Search(q));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            });
        });
        if keep {
            self.adv = Some(a);
        }
    }

    pub fn welcome_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.22).max(20.0));
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                logo(ui, r);
                ui.add_space(16.0);
                ui.label(RichText::new("gmail-rs").font(font(32.0)).color(pal.text));
                ui.add_space(6.0);
                ui.label(RichText::new("Sign in with your Google account to read your mail here.").color(pal.dim));
                ui.add_space(24.0);
                if self.signing_in.is_some() {
                    ui.label(RichText::new("Finish signing in with your browser…").color(pal.text));
                    ui.add_space(8.0);
                    if ui.button("Cancel").clicked() {
                        self.cancel_sign_in();
                    }
                } else if pill(ui, "Sign in with Google", Some(icon::PERSON), pal.accent, pal.accent_text).clicked() {
                    self.acts.push(Act::SignIn);
                }
                if let Some(e) = &self.sign_in_error {
                    ui.add_space(12.0);
                    ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red)));
                }
                if self.client.is_none() {
                    ui.add_space(20.0);
                    ui.label(RichText::new("You need your own free Google OAuth client (Desktop app) with the Gmail API turned on.\nDownload its JSON and put it in %APPDATA%\\gmail-rs.").color(pal.dim));
                }
            });
        });
    }

    pub fn toasts_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let t = crate::app::now(ctx);
        let toasts: Vec<(u64, String, bool, Option<(String, String)>, f64)> = self.toasts.iter().map(|x| (x.id, x.text.clone(), x.undo.is_some(), x.view.clone(), x.until)).collect();
        let mut y = -24.0;
        for (id, text, undo, view, until) in toasts.into_iter().rev() {
            let left = until - t;
            let shown = egui::Area::new(Id::new(("toast", id))).anchor(Align2::LEFT_BOTTOM, vec2(24.0, y)).order(egui::Order::Tooltip).show(ctx, |ui| {
                Frame::new().fill(if pal.dark { hex(0xe3e3e3) } else { hex(0x1f1f1f) }).corner_radius(8.0).inner_margin(Margin { left: 16, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
                    ui.set_min_width(280.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(36.0);
                        let fg = if pal.dark { hex(0x1f1f1f) } else { hex(0xf2f2f2) };
                        let act = if pal.dark { hex(0x0b57d0) } else { hex(0xa8c7fa) };
                        ui.label(crate::bidi::wt(ui, RichText::new(&text).color(fg)));
                        ui.add_space(16.0);
                        if undo && ui.add(egui::Button::new(RichText::new("Undo").font(bold(14.0)).color(act)).frame(false)).clicked() {
                            self.acts.push(Act::Undo(id));
                        }
                        if let Some((acct, thread)) = &view {
                            if !thread.is_empty() && ui.add(egui::Button::new(RichText::new("View message").font(bold(14.0)).color(act)).frame(false)).clicked() {
                                // "me" may be another account by now
                                if let Some(i) = self.accts.iter().position(|a| a.info.email == *acct) {
                                    if i != self.cur {
                                        self.acts.push(Act::Switch(i));
                                    }
                                    self.acts.push(Act::Open(thread.clone()));
                                }
                                self.toasts.retain(|x| x.id != id);
                            }
                        }
                        let _ = left;
                        if ui.add(egui::Button::new(RichText::new(icon::CLOSE).font(icon_font(11.0)).color(fg)).frame(false)).clicked() {
                            self.toasts.retain(|x| x.id != id);
                        }
                    });
                });
            });
            // under the pointer it waits, so there's time to read it and press Undo (a message
            // waiting to be sent still goes at its time)
            if shown.response.contains_pointer() && !self.sends.iter().any(|p| p.toast == id) {
                if let Some(x) = self.toasts.iter_mut().find(|x| x.id == id) {
                    x.until = x.until.max(t + 2.0);
                }
            }
            y -= 56.0;
        }
    }

    pub fn popup_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let Some(mut p) = self.popup.take() else { return };
        let mut keep = true;
        let resp = egui::Modal::new(Id::new("popup")).frame(Frame::popup(&ctx.global_style()).fill(pal.panel).corner_radius(16.0).inner_margin(Margin::same(20))).show(ctx, |ui| match &mut p {
            Popup::Confirm { text, ok, act } => {
                ui.set_width(380.0);
                ui.label(crate::bidi::wt(ui, RichText::new(text.as_str()).color(pal.text)));
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill(ui, ok, None, pal.accent, pal.accent_text).clicked() {
                            self.acts.push(act.clone());
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Popup::Link { compose, sel, text, url, first } => {
                ui.set_width(420.0);
                ui.label(RichText::new("Link").font(font(20.0)).color(pal.text));
                ui.add_space(10.0);
                ui.label(RichText::new("Text to show").size(12.0).color(pal.dim));
                let a = crate::bidi::text_edit(ui, text, font(14.0), false, "link_text", |t| t.desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
                ui.add_space(6.0);
                ui.label(RichText::new("Web address or email address").size(12.0).color(pal.dim));
                let b = crate::bidi::text_edit(ui, url, font(14.0), false, "link_url", |t| t.desired_width(f32::INFINITY).hint_text("example.com").margin(Margin::symmetric(8, 6)));
                if std::mem::take(first) {
                    if text.is_empty() { a.request_focus() } else { b.request_focus() }
                }
                ui.add_space(16.0);
                let enter = (a.lost_focus() || b.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if (pill(ui, "Apply", None, pal.accent, pal.accent_text).clicked() || enter) && !url.trim().is_empty() {
                            self.set_link(*compose, *sel, text, url);
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Popup::NewLabel { name, apply } => {
                ui.set_width(380.0);
                ui.label(RichText::new("New label").font(font(20.0)).color(pal.text));
                ui.add_space(12.0);
                ui.label(RichText::new("Please enter a new label name:").color(pal.dim));
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                r.request_focus();
                ui.label(RichText::new("Use / to nest it under another label (Projects/Website).").size(12.0).color(pal.faint));
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (pill(ui, "Create", None, pal.accent, pal.accent_text).clicked() || enter) && !name.trim().is_empty() {
                            self.acts.push(Act::NewLabel(name.trim().to_string(), apply.clone()));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Popup::Labels { ids, filter, checked, mv } => {
                ui.set_width(300.0);
                ui.label(crate::bidi::wt(ui, RichText::new(if *mv { "Move to:" } else { "Label as:" }).color(pal.dim)));
                let r = ui.add(egui::TextEdit::singleline(filter).desired_width(f32::INFINITY).hint_text("Search"));
                r.request_focus();
                ui.add_space(6.0);
                // every account has its own labels
                let owners = self.by_owner(ids);
                let mixed = owners.len() > 1;
                if mixed {
                    ui.label(crate::bidi::wt(ui, RichText::new("These are from different accounts, which have their own labels. Choose conversations from one account to use its labels.").size(12.0).color(pal.dim)));
                    ui.add_space(6.0);
                }
                let Some(a) = self.accts.get(owners.first().map_or(self.cur, |o| o.0)) else { return };
                let mut labels: Vec<(String, String)> = a.labels.iter().filter(|l| !l.system && !mixed).map(|l| (l.id.clone(), l.name.clone())).collect();
                labels.sort_by_key(|l| l.1.to_lowercase());
                if *mv {
                    labels.insert(0, (SPAM.into(), "Spam".into()));
                    labels.insert(0, (INBOX.into(), "Inbox".into()));
                    labels.push((TRASH.into(), "Trash".into()));
                }
                let f = filter.to_lowercase();
                labels.retain(|l| f.is_empty() || l.1.to_lowercase().contains(&f));
                // which labels the conversations have now
                let have: HashMap<String, usize> = {
                    let mut m = HashMap::new();
                    for t in a.lists.values().flat_map(|l| l.threads.iter()).filter(|t| ids.contains(&t.id)) {
                        for l in t.labels() {
                            *m.entry(l).or_insert(0) += 1;
                        }
                    }
                    m
                };
                let n = ids.len().max(1);
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (id, name) in &labels {
                        if *mv {
                            if ui.add(egui::Button::new(crate::bidi::wt(ui, RichText::new(name).color(pal.text))).frame(false).min_size(vec2(260.0, 28.0))).clicked() {
                                let home = self.folder.home_label().map(String::from);
                                let ids = ids.clone();
                                if id == TRASH {
                                    self.acts.push(Act::Trash(ids));
                                } else {
                                    let remove: Vec<String> = home.into_iter().filter(|h| h != id).collect();
                                    self.acts.push(Act::Modify { ids, add: vec![id.clone()], remove, toast: Some(format!("Moved to \"{name}\".")), drop: true, undo: true });
                                }
                                keep = false;
                            }
                        } else {
                            let initial = have.get(id).copied().unwrap_or(0) >= n;
                            let mut on = checked.get(id).copied().unwrap_or(initial);
                            if ui.checkbox(&mut on, name.as_str()).changed() {
                                checked.insert(id.clone(), on);
                            }
                        }
                    }
                });
                ui.separator();
                if !mixed && ui.add(egui::Button::new(RichText::new("Create new").color(pal.text)).frame(false)).clicked() {
                    let ids = ids.clone();
                    let name = filter.clone();
                    keep = false;
                    self.pending_new_label(name, ids);
                }
                if !*mv && !checked.is_empty() && ui.button("Apply").clicked() {
                    let add: Vec<String> = checked.iter().filter(|(_, v)| **v).map(|(k, _)| k.clone()).collect();
                    let remove: Vec<String> = checked.iter().filter(|(_, v)| !**v).map(|(k, _)| k.clone()).collect();
                    self.acts.push(Act::Modify { ids: ids.clone(), add, remove, toast: Some("Labels updated.".into()), drop: false, undo: true });
                    keep = false;
                }
            }
            Popup::EditLabel { id, name } => {
                ui.set_width(380.0);
                ui.label(RichText::new("Edit label").font(font(20.0)).color(pal.text));
                ui.add_space(12.0);
                ui.label(RichText::new("Label name:").color(pal.dim));
                let r = crate::bidi::text_edit(ui, name, font(14.0), false, "edit_label", |t| t.desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                ui.label(RichText::new("Use / to nest it under another label (Projects/Website). Its sublabels move with it.").size(12.0).color(pal.faint));
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (pill(ui, "Save", None, pal.accent, pal.accent_text).clicked() || enter) && !name.trim().is_empty() {
                            self.acts.push(Act::EditLabel { id: id.clone(), name: Some(name.trim().trim_matches('/').to_string()), color: None, show: None });
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Popup::Unsubscribe { who, acct, http, mailto, one_click } => {
                ui.set_width(420.0);
                ui.label(crate::bidi::wt(ui, RichText::new(format!("Unsubscribe from {who}?")).font(font(20.0)).color(pal.text)));
                ui.add_space(10.0);
                // how it'll be done: a request in the background, a mail, or their web page
                let (how, ok) = if *one_click && http.is_some() {
                    (format!("gmail-rs will ask {who} to stop sending you mail. It can take a few days."), "Unsubscribe")
                } else if mailto.is_some() {
                    (format!("gmail-rs will send {who} an unsubscribe mail from {acct}. You'll have a few seconds to undo it."), "Unsubscribe")
                } else {
                    (format!("{who} needs you to finish on their website. It opens in your browser."), "Go to website")
                };
                ui.label(crate::bidi::wt(ui, RichText::new(how).color(pal.dim)));
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill(ui, ok, None, pal.accent, pal.accent_text).clicked() {
                            keep = false;
                            if let (true, Some(url)) = (*one_click, http.clone()) {
                                let (who, url2) = (who.clone(), url.clone());
                                if self.demo {
                                    self.hub.send_now(crate::mail::Ev::Unsubscribed { who, url, ok: true });
                                } else {
                                    self.hub.run(move || {
                                        let r = crate::auth::agent().post(&url2).header("Content-Type", "application/x-www-form-urlencoded").send("List-Unsubscribe=One-Click");
                                        let ok = r.is_ok_and(|r| r.status().is_success());
                                        crate::mail::Ev::Unsubscribed { who, url: url2, ok }
                                    });
                                }
                            } else if let Some(m) = mailto.clone() {
                                let info = self.accts.iter().find(|a| a.info.email == *acct).map(|a| a.info.clone()).unwrap_or_default();
                                let mut c = crate::compose::Compose::mailto(self.next_id, &info, m.trim_start_matches("mailto:").trim_start_matches("MAILTO:"));
                                self.next_id += 1;
                                if c.subject.trim().is_empty() {
                                    c.subject = "Unsubscribe".into();
                                }
                                if c.body.trim().is_empty() {
                                    c.body = "Unsubscribe".into();
                                }
                                self.send(c);
                            } else if let Some(u) = http.clone() {
                                crate::sys::launch(u);
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Popup::Help => {
                ui.set_width(560.0);
                ui.label(RichText::new("Keyboard shortcuts").font(font(20.0)).color(pal.text));
                ui.add_space(8.0);
                egui::Grid::new("keys").num_columns(4).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                    let rows = [
                        ("c or Ctrl+N", "Compose"),
                        ("/", "Search"),
                        ("↓ ↑ or j / k", "Older / newer"),
                        ("o or Enter", "Open"),
                        ("u", "Back to list"),
                        ("e", "Archive"),
                        ("y", "Remove from this label"),
                        ("#", "Delete"),
                        ("!", "Report spam"),
                        ("s", "Star"),
                        ("x", "Select"),
                        ("Shift+click", "Select a range"),
                        ("Shift+i / u", "Mark read / unread"),
                        ("r / a / f", "Reply / all / forward"),
                        ("n / p", "Next / previous message"),
                        ("; / :", "Expand / collapse all"),
                        ("l / v", "Label / move"),
                        ("+ / -", "Important / not"),
                        ("z or Ctrl+Z", "Undo"),
                        ("Mouse back / forward", "Back to list / reopen"),
                        ("g then i/s/t/d/a", "Go to folder"),
                        ("g then u", "All inboxes"),
                        ("Ctrl+1…9", "Switch account"),
                        ("Ctrl+Enter", "Send"),
                        ("Ctrl+B / I / U", "Bold / italic / underline"),
                        ("Ctrl+K", "Link"),
                        ("Ctrl+Shift+8 / 7", "Bullets / numbers"),
                        ("Ctrl+Shift+X", "Strikethrough"),
                        ("Ctrl+\\", "Remove formatting"),
                    ];
                    for (i, (k, d)) in rows.iter().enumerate() {
                        ui.label(crate::bidi::wt(ui, RichText::new(*k).font(bold(13.0)).color(pal.text)));
                        ui.label(crate::bidi::wt(ui, RichText::new(*d).color(pal.dim)));
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(12.0);
                if ui.button("Close").clicked() {
                    keep = false;
                }
            }
        });
        // above the message windows, which are on the same level
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, Id::new("popup")));
        if resp.should_close() {
            keep = false;
        }
        if keep && self.popup.is_none() {
            self.popup = Some(p);
        }
    }

    fn pending_new_label(&mut self, name: String, ids: Vec<String>) {
        self.popup = Some(Popup::NewLabel { name, apply: ids });
    }
}

/// The app logo: a white envelope on a red rounded square.
/// The app icon (src/icon.rs), the same picture as the exe, taskbar and notifications.
pub fn logo(ui: &egui::Ui, r: egui::Rect) {
    let key = Id::new("app_logo_texture");
    let tex = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
        let n = 128;
        let img = egui::ColorImage::from_rgba_unmultiplied([n, n], &crate::icon::smooth(n));
        let t = ui.ctx().load_texture("app_logo", img, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(key, t.clone()));
        t
    });
    egui::Image::new((tex.id(), r.size())).paint_at(ui, r);
}
