//! The frame of the window: the top bar (menu, logo, search, settings, accounts), the account
//! switcher, the welcome screen, toasts and small dialogs.

use crate::app::{Act, App, Page, Popup};
use crate::bidi::Tip;
use crate::model::*;
use crate::theme::{bold, font, hex, icon, icon_font, medium};
use crate::widgets::{avatar, hline, icon_at, icon_btn, pill, thousands};
use egui::{Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, pos2, vec2};
use std::collections::HashMap;

impl App {
    pub fn main_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        egui::Panel::top("top")
            .frame(Frame::new().inner_margin(Margin { left: 8, right: 12, top: 8, bottom: 8 }))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.top_bar(ui));

        let collapsed = self.s.sidebar_collapsed;
        self.nav_out = collapsed && self.nav_comes_out(&ctx);
        egui::Panel::left("nav")
            .exact_size(if collapsed { 72.0 } else { 256.0 })
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin { left: 8, right: 0, top: 0, bottom: 8 }))
            .show(ui, |ui| {
                if !self.nav_out {
                    self.nav_ui(ui);
                }
            });

        egui::CentralPanel::no_frame().frame(Frame::new().inner_margin(Margin { left: 0, right: 16, top: 0, bottom: 16 })).show(ui, |ui| {
            let panel = Frame::new().fill(pal.sheet).corner_radius(CornerRadius::same(16)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                // (a page that slides in does so under the panel's edge)
                ui.shrink_clip_rect(ui.max_rect());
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
                // (without room for two there's one)
                let beside = self.s.reading_pane && ui.available_width() >= 700.0;
                let period = page_no * 2 + i64::from(!beside && self.open.is_some());
                crate::anim::page(ui, view, period, |ui| {
                    // (the combined inbox says it itself, for all of them)
                    let said = |e: &String| self.folder.is_unified() && self.open.is_none() && self.page == Page::Mail && crate::outbox::signed_out(e);
                    if let Some(e) = self.acct().and_then(|a| a.error.clone()).filter(|e| !said(e)) {
                        self.account_banner(ui, &e);
                    }
                    self.away_banner(ui);
                    if self.page == Page::Settings {
                        self.settings_ui(ui);
                    } else if beside {
                        let all = ui.available_rect_before_wrap();
                        let w = all.width();
                        let lw = (w * self.s.split).clamp(330.0, w - 330.0).round();
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui_with_layout(vec2(lw, ui.available_height()), Layout::top_down(Align::Min), |ui| {
                                ui.set_width(lw);
                                self.list_ui(ui, true);
                            });
                            let r = ui.available_rect_before_wrap();
                            ui.painter().vline(r.left(), r.y_range(), Stroke::new(1.0, pal.line));
                            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Min), |ui| {
                                if self.open.is_some() {
                                    self.reader_ui(ui);
                                    return;
                                }
                                let n = self.selected.len();
                                ui.add_space(ui.available_height() * 0.4);
                                let text = match n {
                                    0 => "No conversations selected".to_string(),
                                    1 => "1 conversation selected".into(),
                                    _ => format!("{} conversations selected", thousands(n as u32)),
                                };
                                ui.vertical_centered(|ui| ui.label(RichText::new(text).color(pal.dim)));
                            });
                        });
                        // the line between them can be moved
                        let grip = Rect::from_min_max(pos2(all.left() + lw - 1.0, all.top()), pos2(all.left() + lw + 7.0, all.bottom()));
                        let r = ui.interact(grip, Id::new("split"), Sense::drag()).on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
                        if r.hovered() || r.dragged() {
                            ui.painter().vline(all.left() + lw, all.y_range(), Stroke::new(2.0, pal.accent));
                        }
                        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged()) {
                            self.s.split = ((p.x - all.left()).clamp(330.0, w - 330.0) / w).clamp(0.1, 0.9);
                        }
                        if r.drag_stopped() {
                            self.s.save();
                        }
                    } else if self.open.is_some() {
                        self.reader_ui(ui);
                    } else {
                        self.list_ui(ui, false);
                    }
                });
            });
            // (the rows of the list go into the corners)
            ui.painter().add(crate::ground::corners(panel.response.rect, 16.0, ctx.pixels_per_point()));
        });
        if self.nav_out {
            // the whole column, over the list
            let area = Rect::from_min_max(pos2(0.0, 64.0), pos2(256.0, ctx.content_rect().bottom()));
            egui::Area::new(Id::new("nav_out")).fixed_pos(area.min).order(egui::Order::Middle).constrain(false).show(&ctx, |ui| {
                let shadow = egui::Shadow { offset: [3, 0], blur: 12, spread: 0, color: Color32::from_black_alpha(if pal.dark { 130 } else { 50 }) };
                let round = CornerRadius { nw: 0, sw: 0, ne: 16, se: 16 };
                ui.painter().add(shadow.as_shape(area, round));
                ui.painter().add(crate::ground::hole(area, round));
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(area.min + vec2(8.0, 0.0), area.max - vec2(0.0, 8.0))));
                self.nav_ui(&mut inner);
                ui.advance_cursor_after_rect(area);
            });
        }
        if self.account_menu {
            self.account_menu_ui(&ctx);
        }
        self.options_ui(&ctx);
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

    /// Whether the mouse has been on the folded left column long enough for all of it to come out
    /// (and hasn't left it since).
    fn nav_comes_out(&self, ctx: &egui::Context) -> bool {
        let since = Id::new("on_nav");
        let w = if self.nav_out { 256.0 } else { 72.0 };
        // (not under a window that lies over it)
        let at = ctx.input(|i| i.pointer.hover_pos()).filter(|p| p.x < w && p.y > 64.0);
        let free = at.is_some_and(|p| ctx.layer_id_at(p).is_none_or(|l| l.order < egui::Order::Middle || l.id == Id::new("nav_out")));
        let menu = self.nav_out && egui::Popup::is_any_open(ctx);
        if !menu && (!free || self.popup.is_some() || self.preview.is_some()) {
            ctx.data_mut(|d| d.remove::<f64>(since));
            return false;
        }
        let t = ctx.input(|i| i.time);
        let from = ctx.data_mut(|d| *d.get_temp_mut_or(since, t));
        // (what's being clicked on doesn't go away under the mouse)
        let clicking = ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
        if !self.nav_out && (t - from < 0.25 || clicking) {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
            return false;
        }
        true
    }

    fn account_banner(&mut self, ui: &mut egui::Ui, e: &str) {
        let pal = self.pal;
        let reauth = e == crate::auth::REAUTH || e.contains("invalid_grant");
        let api_off = e == crate::api::API_OFF;
        Frame::new().fill(if pal.dark { hex(0x41331c) } else { hex(0xfef7e0) }).corner_radius(CornerRadius { nw: 16, ne: 16, sw: 0, se: 0 }).inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::INFO).font(icon_font(16.0)).color(pal.dim));
                let text = if !reauth {
                    e.to_string()
                } else if self.signing_in.is_some() {
                    "Finish signing in with your browser…".to_string()
                } else {
                    format!("{}: please sign in again.", self.me())
                };
                ui.label(crate::bidi::wt(ui, RichText::new(text).color(pal.text)));
                ui.add_space(6.0);
                if reauth && self.signing_in.is_some() {
                    if crate::widgets::link(ui, &pal, None, "Cancel").clicked() {
                        self.cancel_sign_in();
                    }
                } else if reauth && crate::widgets::link(ui, &pal, None, "Sign in").clicked() {
                    self.acts.push(Act::SignInAs(self.me()));
                }
                if api_off {
                    if crate::widgets::link(ui, &pal, None, "Enable the Gmail API").clicked() {
                        if let Some(c) = &self.client {
                            crate::sys::launch(crate::api::enable_url(c));
                        }
                    }
                    if crate::widgets::link(ui, &pal, None, "Try again").clicked() {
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
            // logo (nothing up here moves when the left column is folded)
            let (r, resp) = ui.allocate_exact_size(vec2(120.0, 40.0), Sense::click());
            let ir = egui::Rect::from_center_size(egui::pos2(r.left() + 18.0, r.center().y), vec2(32.0, 32.0));
            logo(ui, ir);
            crate::bidi::text(ui.painter(), egui::pos2(ir.right() + 8.0, r.center().y), Align2::LEFT_CENTER, "gmail-rs", font(22.0), pal.dim);
            if resp.clicked() {
                self.acts.push(Act::Home);
            }
            ui.add_space((196.0 - ui.min_rect().width()).max(0.0) + 52.0);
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
            let (sr, _) = ui.allocate_exact_size(vec2(sw, 48.0), Sense::hover());
            self.search_box(ui, sr);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // the signed-in account: avatar with a ring, name and address; opens the switcher
                if let Some(a) = self.accts.get(self.cur) {
                    let info = a.info.clone();
                    let (r, resp) = ui.allocate_exact_size(vec2(chip_w, 46.0), Sense::click());
                    let open = self.account_menu;
                    let bg = if resp.hovered() || open { pal.hover } else if wide { pal.boxed } else { Color32::TRANSPARENT };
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
                        crate::bidi::text(ui.painter(), egui::pos2(r.right() - 16.0, r.center().y), Align2::CENTER_CENTER, if open { icon::UP } else { icon::DOWN }, icon_font(14.0), pal.dim);
                    } else {
                        // a small caret on the avatar so it reads as a menu
                        let c = egui::pos2(ar.right() + 3.0, ar.bottom() - 1.0);
                        ui.painter().circle_filled(c, 8.0, pal.panel);
                        crate::widgets::triangle(ui.painter(), c, pal.dim);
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
                    ui.painter().circle_filled(c, 18.0, if resp.hovered() { pal.hover } else { pal.boxed });
                    ui.painter().circle_stroke(c, 18.0, Stroke::new(1.0, pal.line));
                    crate::bidi::text(ui.painter(), c, Align2::CENTER_CENTER, format!("+{more}"), bold(13.0), pal.text);
                    let hidden: Vec<String> = self.accts.iter().enumerate().filter(|(i, _)| *i != self.cur).skip(shown).map(|(_, a)| a.info.email.clone()).collect();
                    if resp.tip(format!("{more} more accounts:\n{}", hidden.join("\n"))).clicked() {
                        self.account_menu = !self.account_menu;
                        self.account_menu_frame = ui.ctx().cumulative_frame_nr();
                    }
                }
                // the other accounts, one click away, with their unread counts
                let demo = self.demo;
                let mut others: Vec<(usize, crate::config::AccountInfo, u32, bool)> = self.accts.iter().enumerate().filter(|(i, _)| *i != self.cur).map(|(i, a)| (i, a.info.clone(), a.unread, !demo && a.signed_out())).collect();
                others.truncate(shown);
                for (i, info, unread, out) in others.into_iter().rev() {
                    let (r, resp) = ui.allocate_exact_size(vec2(slot - 6.0, 46.0), Sense::click());
                    let d = slot - 8.0;
                    let ar = egui::Rect::from_center_size(r.center(), vec2(d, d));
                    if resp.hovered() {
                        ui.painter().circle_filled(r.center(), d / 2.0 + 3.0, pal.hover);
                    }
                    avatar(ui, &mut self.images, ar, &info.name, &info.email, &info.picture);
                    if unread > 0 || out {
                        // Gmail-style count in the corner, small enough to leave the face visible
                        let txt = if out { "!".to_string() } else if unread > 99 { "99+".to_string() } else { unread.to_string() };
                        let g = crate::bidi::no_wrap(ui.painter(), txt, bold(9.0), Color32::WHITE);
                        let bw = (g.size().x + 6.0).max(14.0);
                        let br = egui::Rect::from_min_size(egui::pos2(ar.right() - bw + 6.0, ar.top() - 5.0), vec2(bw, 14.0));
                        ui.painter().add(crate::ground::hole(br.expand(1.5), 9));
                        ui.painter().rect_filled(br, CornerRadius::same(7), pal.red);
                        ui.painter().galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
                    }
                    let n = i + 1;
                    let key = if n <= 9 { format!(" · Ctrl+{n}") } else { String::new() };
                    let state = if out { "Signed out".to_string() } else { format!("{} unread", thousands(unread)) };
                    if resp.tip(format!("Switch to {}\n{}\n{state}{key}", info.name, info.email)).clicked() {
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
                    let rows: Vec<(usize, crate::config::AccountInfo, u32, bool)> = self.accts.iter().enumerate().filter(|(i, _)| *i != self.cur).map(|(i, a)| (i, a.info.clone(), a.unread, !demo && a.signed_out())).collect();
                    if !rows.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(20.0);
                            ui.label(RichText::new(format!("Your other accounts ({})", rows.len())).size(12.0).strong().color(pal.dim));
                        });
                    }
                    // all of them, scrolling when the window is too short to fit them
                    let several = !rows.is_empty();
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
                    if several {
                        hline(ui, pal.line);
                    }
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
                        self.acts.push(Act::SignOut(self.cur));
                        close = true;
                    }
                });
                if self.accts.len() > 1 {
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Ctrl+1…9 switches accounts").size(12.0).color(pal.faint));
                    });
                }
            });
        });
        if close || ctx.cumulative_frame_nr() != self.account_menu_frame && resp.response.clicked_elsewhere() && !ctx.input(|i| i.pointer.any_down()) && ctx.input(|i| i.pointer.any_released()) {
            self.account_menu = false;
        }
    }

    pub fn welcome_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        egui::CentralPanel::no_frame().show(ui, |ui| {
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
                } else if pill(ui, "Sign in with Google", Some(icon::PERSON), pal.main, pal.main_text).clicked() {
                    self.acts.push(Act::SignIn);
                }
                if let Some(e) = self.sign_in_error.as_ref().filter(|_| self.signing_in.is_none()) {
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
        let toasts: Vec<_> = self.toasts.iter().map(|x| (x.id, x.text.clone(), x.undo.is_some(), x.view.clone(), x.files.clone(), x.act.clone())).collect();
        let screen = ctx.content_rect().width();
        let mut y = -24.0;
        for (id, text, undo, view, files, more) in toasts.into_iter().rev() {
            let fg = if pal.dark { hex(0x1f1f1f) } else { hex(0xf2f2f2) };
            let act = if pal.dark { hex(0x0b57d0) } else { hex(0xa8c7fa) };
            // what can be done about it, then the × at the end
            let mut buttons: Vec<&str> = vec![];
            if undo {
                buttons.push("Undo");
            }
            if let Some((name, _)) = &more {
                buttons.push(name);
            }
            let coming = view.as_ref().is_some_and(|v| v.1.is_empty());
            if view.is_some() {
                buttons.push("View message");
            }
            if files.len() == 1 {
                buttons.push("Open");
            }
            if !files.is_empty() {
                buttons.push("Show in folder");
            }
            let shown = egui::Area::new(Id::new(("toast", id))).anchor(Align2::LEFT_BOTTOM, vec2(24.0, y)).order(egui::Order::Tooltip).show(ctx, |ui| {
                let names: Vec<_> = buttons.iter().map(|b| crate::bidi::no_wrap(ui.painter(), *b, medium(14.0), act)).collect();
                let room: f32 = names.iter().map(|g| g.size().x + 16.0).sum::<f32>() + 48.0;
                // long ones wrap, with room left for the buttons
                let mut job = crate::bidi::sentence(&text, font(14.0), fg);
                job.wrap.max_width = (screen - 64.0 - room).clamp(160.0, 640.0);
                let g = ui.painter().layout_job(job);
                // (as wide for "Sending…" as for "Message sent", or its buttons would move)
                let wide = |s: &str| ui.painter().layout_no_wrap(s.into(), font(14.0), fg).size().x;
                let wide = if view.is_some() { g.size().x.max(wide("Message sent")).max(wide("Sending… 99%")) } else { g.size().x };
                let size = vec2((16.0 + wide + 8.0 + room).max(304.0), (g.size().y + 28.0).max(48.0)).round();
                let (r, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(8), if pal.dark { hex(0xe3e3e3) } else { hex(0x1f1f1f) });
                ui.painter().galley(pos2(r.left() + 16.0, r.center().y - g.size().y / 2.0), g, fg);
                let mut x = r.right() - 44.0;
                let glow = fg.gamma_multiply(0.1);
                if icon_at(ui, Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), vec2(32.0, 32.0)), Id::new(("toast ×", id)), icon::CLOSE, "Close", 13.5, fg, glow).clicked() {
                    self.toasts.retain(|x| x.id != id);
                }
                let mut clicked = "";
                for (name, g) in buttons.iter().zip(names).rev() {
                    let b = Rect::from_min_max(pos2(x - g.size().x - 16.0, r.center().y - 16.0), pos2(x, r.center().y + 16.0));
                    x = b.left();
                    if coming && *name == "View message" {
                        continue;
                    }
                    let resp = ui.interact(b, Id::new(("toast button", id, name)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        ui.painter().rect_filled(b, CornerRadius::same(4), act.gamma_multiply(0.12));
                    }
                    ui.painter().galley(b.center() - g.size() / 2.0, g, act);
                    if resp.clicked() {
                        clicked = name;
                    }
                }
                match (clicked, &view, &files[..]) {
                    ("", ..) => {}
                    ("Undo", ..) => self.acts.push(Act::Undo(id)),
                    ("View message", Some((acct, thread)), _) => {
                        // "me" may be another account by now
                        if let Some(i) = self.accts.iter().position(|a| a.info.email == *acct) {
                            if i != self.cur {
                                self.acts.push(Act::Visit(i));
                            }
                            self.acts.push(Act::Open(thread.clone()));
                        }
                        self.toasts.retain(|x| x.id != id);
                    }
                    ("Open", _, [one]) => {
                        crate::sys::launch(one);
                        self.toasts.retain(|x| x.id != id);
                    }
                    ("Show in folder", _, [_, ..]) => {
                        self.show_in_folder(files.clone());
                        self.toasts.retain(|x| x.id != id);
                    }
                    _ => self.acts.extend(more.as_ref().map(|m| m.1.clone())),
                }
                resp
            });
            // under the pointer it waits, so there's time to read it and to press its buttons
            if shown.response.contains_pointer() {
                if let Some(x) = self.toasts.iter_mut().find(|x| x.id == id) {
                    x.until = x.until.max(t + 2.0);
                }
            }
            y -= shown.response.rect.height() + 8.0;
        }
    }

    pub fn popup_ui(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let Some(mut p) = self.popup.take() else { return };
        let mut keep = true;
        // Enter presses a dialog's main button, but not the Enter that opened it
        let (frame, seen) = (ctx.cumulative_frame_nr(), Id::new("popup_seen"));
        let fresh = ctx.data(|d| d.get_temp::<u64>(seen)).is_none_or(|n| n + 1 < frame);
        ctx.data_mut(|d| d.insert_temp(seen, frame));
        let enter = !fresh && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, modifiers, .. } if !modifiers.any())));
        // like Gmail's menus, at the button they belong to; the others in the middle
        if matches!(&p, Popup::Labels { .. } | Popup::Snooze { pick: None, .. } | Popup::Link { .. }) {
            keep = self.drop_down(ctx, &mut p, enter, fresh);
        } else {
            let frame = Frame::popup(&ctx.global_style()).fill(pal.panel).corner_radius(16.0).inner_margin(Margin::same(20));
            let resp = egui::Modal::new(Id::new("popup")).frame(frame).show(ctx, |ui| self.popup_body(ui, &mut p, &mut keep, enter));
            // above the message windows, which are on the same level (as is a list that's dropped
            // down in the dialog: that one is above it)
            if !egui::Popup::is_any_open(ctx) {
                ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, Id::new("popup")));
            }
            if resp.should_close() {
                keep = false;
            }
        }
        if keep && self.popup.is_none() {
            self.popup = Some(p);
        } else {
            self.popup_at = None;
        }
    }

    /// "Snooze", "Labels", "Move to" and "Insert link" are menus. Returns whether it stays open.
    fn drop_down(&mut self, ctx: &egui::Context, p: &mut Popup, enter: bool, fresh: bool) -> bool {
        let mut keep = true;
        let at = self.popup_at.unwrap_or(ctx.content_rect().center_top() + vec2(-140.0, 120.0));
        let id = Id::new("popup_menu");
        // (a right click in one of its boxes opens a menu over it)
        let over = egui::Popup::is_any_open(ctx);
        let frame = Frame::menu(&ctx.global_style()).inner_margin(Margin::symmetric(0, 8));
        let area = egui::Area::new(id).order(egui::Order::Foreground).kind(egui::UiKind::Menu).fixed_pos(at).constrain_to(ctx.content_rect().shrink(8.0));
        if fresh {
            // (it has the keyboard now, not the button that opened it)
            ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
        }
        let shown = area.show(ctx, |ui| {
            frame.show(ui, |ui| match p {
                Popup::Link { .. } => self.link_box(ui, p, enter, &mut keep),
                Popup::Labels { ids, filter, checked, mv } => self.labels_menu(ui, ids, filter, checked, *mv, (enter, fresh), &mut keep),
                Popup::Snooze { ids, pick } => self.snooze_menu(ui, ids, pick, (enter, fresh), &mut keep),
                _ => {}
            })
        });
        if over || egui::Popup::is_any_open(ctx) {
            return keep;
        }
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, id));
        // a click somewhere else closes it
        let rect = shown.response.rect;
        if !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|q| !rect.contains(q))) {
            self.shut = Some((self.presses, p.kind()));
            return false;
        }
        keep && !ctx.input(|i| i.key_pressed(egui::Key::Escape))
    }

    /// "Label as" and "Move to": the labels, found by typing or with the arrows.
    #[allow(clippy::too_many_arguments)]
    fn labels_menu(&mut self, ui: &mut egui::Ui, ids: &[String], filter: &mut String, checked: &mut HashMap<String, bool>, mv: bool, (enter, fresh): (bool, bool), keep: &mut bool) {
        let pal = self.pal;
        const W: f32 = 280.0;
        ui.set_width(W);
        ui.spacing_mut().item_spacing.y = 0.0;
        // every account has its own labels
        let owners = self.by_owner(ids);
        let mixed = owners.len() > 1;
        let side = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(W - 32.0);
                    add(ui);
                });
            });
        };
        side(ui, &mut |ui| {
            ui.label(RichText::new(if mv { "Move to:" } else { "Label as:" }).font(medium(14.0)).color(pal.text));
        });
        let was = filter.clone();
        let mut field = None;
        side(ui, &mut |ui| {
            ui.add_space(4.0);
            let r = crate::edit::text_edit(ui, filter, font(14.0), false, "label_filter", |t| t.desired_width(W - 32.0).frame(Frame::NONE).margin(Margin { left: 0, right: 26, top: 6, bottom: 6 }));
            let line = r.rect.with_min_y(r.rect.bottom() - 1.0);
            ui.painter().rect_filled(line, 0.0, if r.has_focus() { pal.accent } else { pal.line });
            crate::bidi::text(ui.painter(), pos2(r.rect.right() - 10.0, r.rect.center().y), Align2::CENTER_CENTER, icon::SEARCH, icon_font(13.0), pal.dim);
            field = Some(r);
        });
        if let Some(r) = field.filter(|r| !r.has_focus()) {
            r.request_focus();
        }
        ui.add_space(6.0);
        if mixed {
            side(ui, &mut |ui| {
                ui.label(crate::bidi::wt(ui, RichText::new("These are from different accounts, which have their own labels. Choose conversations from one account to use its labels.").size(12.0).color(pal.dim)));
                ui.add_space(6.0);
            });
        }
        let tabs = self.tabs_on();
        let in_inbox = self.folder.is_inbox();
        let Some(a) = self.accts.get(owners.first().map_or(self.cur, |o| o.0)) else { return };
        let mut labels: Vec<(String, String)> = a.labels.iter().filter(|l| !l.system && !mixed).map(|l| (l.id.clone(), l.name.clone())).collect();
        labels.sort_by_cached_key(|l| label_order(&l.1));
        if mv {
            if !in_inbox {
                labels.insert(0, (INBOX.into(), "Inbox".into()));
            }
            if tabs {
                labels.extend([(CAT_SOCIAL, "Social"), (CAT_UPDATES, "Updates"), (CAT_FORUMS, "Forums"), (CAT_PROMOTIONS, "Promotions")].map(|(i, n)| (i.to_string(), n.to_string())));
            }
            labels.extend([(SPAM, "Spam"), (TRASH, "Trash")].map(|(i, n)| (i.to_string(), n.to_string())));
        }
        let f = filter.trim().to_lowercase();
        let known = labels.iter().any(|l| l.1.to_lowercase() == f);
        labels.retain(|l| f.is_empty() || l.1.to_lowercase().contains(&f));
        // which labels how many of the conversations have now
        let mut have: HashMap<String, usize> = HashMap::new();
        for id in ids {
            let now = a.row(id).map(|t| t.labels()).or_else(|| a.threads.get(id).map(|t| t.labels())).unwrap_or_default();
            now.into_iter().for_each(|l| *have.entry(l).or_insert(0) += 1);
        }
        let n = ids.len().max(1);
        // the row the arrows are at (what's typed goes to the first one that fits)
        let key = Id::new("labels_at");
        let mut at: Option<usize> = ui.data(|d| d.get_temp(key)).flatten().filter(|_| !fresh);
        if was != *filter {
            at = (!f.is_empty()).then_some(0);
        }
        let (down, up) = ui.input(|i| (i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp)));
        if down {
            at = Some(at.map_or(0, |k| k + 1));
        } else if up {
            at = Some(at.map_or(usize::MAX, |k| k.saturating_sub(1)));
        }
        at = at.filter(|_| !labels.is_empty()).map(|k| k.min(labels.len() - 1));
        ui.data_mut(|d| d.insert_temp(key, at));
        let mut apply = enter && at.is_none() && !checked.is_empty();
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            ui.set_width(W);
            for (k, (id, name)) in labels.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(W, 32.0), egui::Sense::click());
                if resp.hovered() || at == Some(k) {
                    ui.painter().rect_filled(r, 0.0, pal.hover);
                }
                if at == Some(k) && (down || up) {
                    ui.scroll_to_rect(r, None);
                }
                let chosen = resp.clicked() || enter && at == Some(k);
                let left = if mv { 16.0 } else { 46.0 };
                let g = crate::bidi::truncated(ui.painter(), name, font(14.0), pal.text, W - left - 12.0);
                ui.painter().galley(pos2(r.left() + left, r.center().y - g.size().y / 2.0), g, pal.text);
                if mv {
                    if chosen {
                        self.move_to(ids.to_vec(), id, name);
                        *keep = false;
                    }
                    continue;
                }
                let there = have.get(id).copied().unwrap_or(0);
                if chosen {
                    // on, off, and (where only some have it) as it was
                    let next = match (checked.get(id), there) {
                        (None, h) => Some(h < n),
                        (Some(true), h) if h > 0 => Some(false),
                        _ => None,
                    };
                    match next {
                        Some(on) => checked.insert(id.clone(), on),
                        None => checked.remove(id),
                    };
                    apply |= enter;
                }
                let ic = match checked.get(id) {
                    Some(true) => icon::BOX_CHECKED,
                    Some(false) => icon::BOX,
                    None if there >= n => icon::BOX_CHECKED,
                    None if there > 0 => icon::BOX_PARTIAL,
                    None => icon::BOX,
                };
                ui.painter().text(pos2(r.left() + 24.0, r.center().y), Align2::CENTER_CENTER, ic, icon_font(14.0), pal.dim);
            }
            if labels.is_empty() && !mixed {
                side(ui, &mut |ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(if f.is_empty() { "There are no labels yet." } else { "No label is called that." }).size(13.0).color(pal.dim));
                    ui.add_space(4.0);
                });
            }
        });
        crate::widgets::menu_line(ui);
        let row = |ui: &mut egui::Ui, text: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(W, 32.0), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 0.0, pal.hover);
            }
            let g = crate::bidi::truncated(ui.painter(), text, font(14.0), pal.text, W - 32.0);
            ui.painter().galley(pos2(r.left() + 16.0, r.center().y - g.size().y / 2.0), g, pal.text);
            resp.clicked()
        };
        if !mv && !checked.is_empty() {
            if row(ui, "Apply") || apply {
                let of = |v: bool| checked.iter().filter(|x| *x.1 == v).map(|x| x.0.clone()).collect::<Vec<String>>();
                let (add, remove) = (of(true), of(false));
                let all = self.accts.get(owners.first().map_or(self.cur, |o| o.0)).map(|a| &a.labels[..]).unwrap_or_default();
                let name = |id: &String| all.iter().find(|l| l.id == *id).map(|l| l.name.clone()).unwrap_or_default();
                let toast = match (&add[..], &remove[..]) {
                    ([l], []) => relabelled(ids.len(), "added to", &name(l)),
                    ([], [l]) => relabelled(ids.len(), "removed from", &name(l)),
                    _ => "Labels updated.".into(),
                };
                self.acts.push(Act::Modify { ids: ids.to_vec(), add, remove, toast: Some(toast), drop: false, undo: true });
                *keep = false;
            }
            return;
        }
        if !mixed {
            let new = if f.is_empty() || known { "Create new".to_string() } else { format!("\"{}\" (create new)", filter.trim()) };
            // (Enter, too, where nothing else fits)
            if row(ui, &new) || enter && labels.is_empty() && !f.is_empty() {
                *keep = false;
                self.popup = Some(Popup::new_label(if known { "" } else { filter.trim() }, "", ids.to_vec()));
            }
        }
        if row(ui, "Manage labels") {
            *keep = false;
            self.acts.push(Act::ManageLabels);
        }
    }

    /// "Move to": out of the folder it's in, into this one.
    fn move_to(&mut self, ids: Vec<String>, id: &str, name: &str) {
        if id == TRASH {
            self.acts.push(Act::Trash(ids));
            return;
        }
        const CATS: [&str; 5] = [CAT_PERSONAL, CAT_SOCIAL, CAT_UPDATES, CAT_FORUMS, CAT_PROMOTIONS];
        let what = if ids.len() == 1 { "Conversation".to_string() } else { format!("{} conversations", ids.len()) };
        let (remove, drop) = if CATS.contains(&id) {
            // (another tab of the inbox)
            (CATS.iter().filter(|c| **c != id).map(|c| c.to_string()).collect(), self.folder.is_inbox())
        } else {
            let home = self.folder.home_label().filter(|h| *h != id).map(String::from);
            let home = home.or_else(|| (id != INBOX && self.any_has(&ids, INBOX)).then(|| INBOX.to_string()));
            let drop = self.folder.home_label().is_some();
            (home.into_iter().collect::<Vec<_>>(), drop)
        };
        self.acts.push(Act::Modify { ids, add: vec![id.to_string()], remove, toast: Some(format!("{what} moved to \"{name}\".")), drop, undo: true });
    }

    fn snooze_menu(&mut self, ui: &mut egui::Ui, ids: &[String], pick: &mut Option<crate::more::Pick>, (enter, fresh): (bool, bool), keep: &mut bool) {
        let pal = self.pal;
        const W: f32 = 290.0;
        ui.set_width(W);
        ui.spacing_mut().item_spacing.y = 0.0;
        let now = chrono::Local::now();
        let times = crate::local::when::snooze(now);
        let snoozed = ids.iter().all(|id| self.local.snooze_of(&self.owner_email(id), id).is_some());
        // the row the arrows are at
        let (key, n) = (Id::new("snooze_at"), times.len() + 1 + snoozed as usize);
        let mut at: Option<usize> = ui.data(|d| d.get_temp(key)).flatten().filter(|_| !fresh);
        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            at = Some(at.map_or(0, |k| (k + 1) % n));
        } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            at = Some(at.map_or(n - 1, |k| (k + n - 1) % n));
        }
        ui.data_mut(|d| d.insert_temp(key, at));
        let mut k = 0;
        let mut row = |ui: &mut egui::Ui, ic: &str, text: &str, right: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(W, 34.0), egui::Sense::click());
            let here = at == Some(k);
            k += 1;
            if resp.hovered() || here {
                ui.painter().rect_filled(r, 0.0, pal.hover);
            }
            let mut x = r.left() + 16.0;
            if !ic.is_empty() {
                ui.painter().text(pos2(x + 9.0, r.center().y), Align2::CENTER_CENTER, ic, icon_font(14.0), pal.dim);
                x += 30.0;
            }
            crate::bidi::text(ui.painter(), pos2(x, r.center().y), Align2::LEFT_CENTER, text, font(14.0), pal.text);
            crate::bidi::text(ui.painter(), pos2(r.right() - 16.0, r.center().y), Align2::RIGHT_CENTER, right, font(13.0), pal.dim);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || enter && here
        };
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.label(RichText::new("Snooze until…").font(medium(14.0)).color(pal.text));
        });
        ui.add_space(4.0);
        for (name, at) in times {
            let right = if at.date_naive() == now.date_naive() { at.format("%-I:%M %p").to_string() } else { at.format("%a, %-I:%M %p").to_string() };
            if row(ui, "", name, &right) {
                self.acts.push(Act::Snooze { ids: ids.to_vec(), until: at.timestamp() });
                *keep = false;
            }
        }
        crate::widgets::menu_line(ui);
        if row(ui, icon::EVENT, "Pick date & time", "") {
            *pick = Some(crate::more::Pick::new());
        }
        if snoozed && row(ui, icon::CLOCK, "Unsnooze", "") {
            self.acts.push(Act::Unsnooze(ids.to_vec()));
            *keep = false;
        }
    }

    fn popup_body(&mut self, ui: &mut egui::Ui, p: &mut Popup, keep: &mut bool, enter: bool) {
        let pal = self.pal;
        match p {
            Popup::Confirm { title, text, ok, act } => {
                ui.set_width(420.0);
                if !title.is_empty() {
                    ui.label(RichText::new(*title).font(font(20.0)).color(pal.text));
                    ui.add_space(10.0);
                }
                ui.label(crate::bidi::wt(ui, RichText::new(text.as_str()).color(pal.text)));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let yes = pill(ui, ok, None, pal.main, pal.main_text).clicked();
                        let no = ui.button("Cancel");
                        if no.clicked() {
                            *keep = false;
                        } else if yes || enter && !no.has_focus() {
                            self.acts.push(act.clone());
                            *keep = false;
                        }
                    });
                });
            }
            Popup::Error { title, text } => {
                ui.set_width(420.0);
                ui.label(crate::bidi::wt(ui, RichText::new(title.as_str()).font(font(20.0)).color(pal.text)));
                ui.add_space(10.0);
                ui.label(crate::bidi::wt(ui, RichText::new(text.as_str()).color(pal.text)));
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill(ui, "OK", None, pal.main, pal.main_text).clicked() || enter {
                            *keep = false;
                        }
                    });
                });
            }
            Popup::Outbox => self.outbox_ui(ui, keep),
            Popup::Label { id, name, nest, under, apply } => {
                *keep = self.label_dialog(ui, id, name, nest, under, apply, enter);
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
                        if pill(ui, ok, None, pal.main, pal.main_text).clicked() || enter {
                            *keep = false;
                            if let (true, Some(url)) = (*one_click, http.clone()) {
                                let (who, url2) = (who.clone(), url.clone());
                                if self.demo {
                                    self.hub.send_now(crate::mail::Ev::Unsubscribed { who, url, ok: true });
                                } else {
                                    self.hub.must(move || {
                                        let r = crate::auth::agent().post(&url2).header("Content-Type", "application/x-www-form-urlencoded").send("List-Unsubscribe=One-Click");
                                        let ok = r.is_ok_and(|r| r.status().is_success());
                                        crate::mail::Ev::Unsubscribed { who, url: url2, ok }
                                    });
                                }
                            } else if let Some(m) = mailto.clone() {
                                let info = self.accts.iter().find(|a| a.info.email == *acct).map(|a| a.info.clone()).unwrap_or_default();
                                let mut c = crate::compose::Compose::mailto(self.next_id, &info, m.trim_start_matches("mailto:").trim_start_matches("MAILTO:"), "");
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
                            *keep = false;
                        }
                    });
                });
            }
            Popup::Help => {
                help(ui, &pal);
                if pill(ui, "Close", None, pal.main, pal.main_text).clicked() || enter {
                    *keep = false;
                }
            }
            other => self.extra_popup(ui, other, keep),
        }
    }

    /// "New label" and "Edit label".
    #[allow(clippy::too_many_arguments)]
    fn label_dialog(&mut self, ui: &mut egui::Ui, id: &Option<String>, name: &mut String, nest: &mut bool, under: &mut String, apply: &[String], enter: bool) -> bool {
        const W: f32 = 380.0;
        let pal = self.pal;
        let new = id.is_none();
        // (every account has its own labels)
        let Some(a) = self.accts.get(apply.first().map_or(self.cur, |t| self.owner(t))) else { return false };
        let mut labels: Vec<&Label> = a.labels.iter().filter(|l| !l.system).collect();
        labels.sort_by_cached_key(|l| label_order(&l.name));
        ui.set_width(W);
        ui.label(RichText::new(if new { "New label" } else { "Edit label" }).font(font(20.0)).color(pal.text));
        ui.add_space(12.0);
        ui.label(RichText::new(if new { "Please enter a new label name:" } else { "Label name:" }).color(pal.dim));
        let r = crate::edit::text_edit(ui, name, font(14.0), false, "label_name", |t| t.desired_width(f32::INFINITY).margin(Margin::symmetric(8, 6)));
        let listed = egui::Popup::is_any_open(ui.ctx());
        if !r.has_focus() && !r.lost_focus() && !listed {
            r.request_focus();
        }
        ui.add_space(8.0);
        // it can't be in itself, or in one that's in it
        let itself = labels.iter().find(|l| id.as_deref() == Some(l.id.as_str())).map(|l| l.name.clone());
        let inside = |n: &str| itself.as_ref().is_some_and(|me| n == me || n.strip_prefix(me.as_str()).is_some_and(|x| x.starts_with('/')));
        let parents: Vec<&str> = labels.iter().map(|l| l.name.as_str()).filter(|n| !inside(n)).collect();
        ui.add_enabled_ui(!parents.is_empty(), |ui| crate::widgets::check(ui, nest, "Nest label under:"));
        ui.add_enabled_ui(*nest, |ui| {
            let shown = if under.is_empty() { "Please select a parent…" } else { under.as_str() };
            let shown = crate::bidi::truncated(ui.painter(), shown, font(14.0), pal.text, W - 48.0);
            crate::widgets::boxed(ui, |ui| egui::ComboBox::from_id_salt("label_under").width(W).height(260.0).selected_text(shown).show_ui(ui, |ui| {
                for ((depth, own), n) in label_depths(&parents).into_iter().zip(&parents) {
                    ui.horizontal(|ui| {
                        ui.add_space(14.0 * depth as f32);
                        let text = crate::bidi::truncated(ui.painter(), &own, font(14.0), pal.text, W - 40.0 - 14.0 * depth as f32);
                        if ui.selectable_label(under == n, text).clicked() {
                            *under = n.to_string();
                            ui.close();
                        }
                    });
                }
            }));
        });
        let own = name.trim().trim_matches('/').trim();
        let full = if *nest && !under.is_empty() { format!("{under}/{own}") } else { own.to_string() };
        let taken = !own.is_empty() && labels.iter().any(|l| id.as_deref() != Some(l.id.as_str()) && l.name.to_lowercase() == full.to_lowercase());
        ui.add_space(8.0);
        if taken {
            ui.label(RichText::new("The label name you have chosen already exists. Please try another name.").size(13.0).color(pal.red));
        }
        ui.add_space(8.0);
        let good = !own.is_empty() && !taken && !(*nest && under.is_empty());
        let mut keep = true;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ok = ui.add_enabled_ui(good, |ui| pill(ui, if new { "Create" } else { "Save" }, None, pal.main, pal.main_text).clicked()).inner;
                if good && (ok || enter && !listed) {
                    self.acts.push(match id {
                        None => Act::NewLabel(full, apply.to_vec()),
                        Some(id) => Act::EditLabel(id.clone(), LabelEdit::Name(full)),
                    });
                    keep = false;
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        keep
    }
}

/// "Keyboard shortcuts", in groups like Gmail's.
fn help(ui: &mut egui::Ui, pal: &crate::theme::Pal) {
    type Group = (&'static str, &'static [(&'static str, &'static str)]);
    const LEFT: [Group; 4] = [
        ("Go to", &[
            ("g then i", "Inbox"),
            ("g then s", "Starred"),
            ("g then b", "Snoozed"),
            ("g then t", "Sent"),
            ("g then d", "Drafts"),
            ("g then a", "All Mail"),
            ("g then u", "All inboxes"),
            ("g then l", "A label"),
            ("g then n / p", "Next / previous page"),
            ("` / ~", "Next / previous inbox tab"),
            ("Ctrl+1…9", "Another account"),
        ]),
        ("Conversations", &[
            ("j / k or ↓ / ↑", "Older / newer conversation"),
            ("o or Enter", "Open"),
            ("u or Esc", "Back to the list"),
            ("n / p", "Next / previous message"),
            ("o or Enter there", "Open / fold the message"),
            ("; / :", "Expand / collapse all"),
            ("Space, Page Down", "Scroll"),
            ("Mouse back / forward", "Back to the list / reopen"),
        ]),
        ("Select", &[("x", "Select conversation"), ("Shift+click", "Select a range"), ("* then a / n", "All / none"), ("* then r / u", "Read / unread"), ("* then s / t", "Starred / not starred")]),
        ("The app", &[("c or Ctrl+N", "Compose"), ("d", "Compose in full screen"), ("/", "Search"), (",", "To the toolbar's buttons"), (".", "More actions"), ("?", "This list"), ("Ctrl + / - / 0", "Zoom in / out / reset"), ("F5 or Ctrl+R", "Refresh")]),
    ];
    const RIGHT: [Group; 3] = [
        ("Actions", &[
            ("r / a / f", "Reply / reply all / forward"),
            ("Shift+r / a / f", "… in a new window"),
            ("e", "Archive"),
            ("y", "Remove from this view"),
            ("#", "Delete"),
            ("!", "Report spam"),
            ("s", "Star"),
            ("b", "Snooze"),
            ("m", "Mute / unmute"),
            ("l / v", "Label as / move to"),
            ("Shift+i / Shift+u", "Mark as read / unread"),
            ("_", "Unread from this message on"),
            ("+ / -", "Important / not important"),
            ("[ / ]", "Archive and go newer / older"),
            ("z or Ctrl+Z", "Undo"),
        ]),
        ("Writing", &[("Ctrl+Enter", "Send"), ("Ctrl+Shift+C / B", "Add Cc / Bcc"), ("Ctrl+Shift+F", "Change who it's from"), ("Ctrl+K", "Insert a link"), ("Ctrl+M", "Spelling suggestions"), ("Ctrl+Shift+V", "Paste without formatting"), ("Ctrl+Shift+D", "Discard draft"), ("Esc", "Close and save as a draft"), ("Shift+Esc", "Back to the mail, it stays open"), ("Esc in the list", "Into the message again"), ("Ctrl+. / ,", "Next / previous message window")]),
        ("Formatting text", &[
            ("Ctrl+B / I / U", "Bold / italic / underline"),
            ("Alt+Shift+5", "Strikethrough"),
            ("Ctrl+Shift+5 / 6", "Previous / next font"),
            ("Ctrl+Shift+- / +", "Smaller / bigger text"),
            ("Ctrl+Shift+7 / 8", "Numbered / bulleted list"),
            ("Ctrl+Shift+9", "Quote"),
            ("Ctrl+[ / ]", "Indent less / more"),
            ("Ctrl+Shift+L / E / R", "Align left / center / right"),
            ("Ctrl+Shift+, / .", "Right-to-left / left-to-right"),
            ("Ctrl+\\", "Remove formatting"),
        ]),
    ];
    let screen = ui.ctx().content_rect().size();
    ui.set_width((screen.x - 80.0).min(860.0));
    ui.label(RichText::new("Keyboard shortcuts").font(font(20.0)).color(pal.text));
    ui.add_space(8.0);
    egui::ScrollArea::vertical().max_height((screen.y - 190.0).max(200.0)).auto_shrink([false, true]).show(ui, |ui| {
        let group = |ui: &mut egui::Ui, (name, rows): &Group| {
            ui.label(RichText::new(*name).font(bold(14.0)).color(pal.accent));
            egui::Grid::new(("keys", name)).num_columns(2).min_col_width(150.0).spacing(vec2(12.0, 5.0)).show(ui, |ui| {
                for (k, d) in *rows {
                    ui.label(crate::bidi::wt_ltr(ui, RichText::new(*k).font(bold(13.0)).color(pal.text)));
                    ui.label(crate::bidi::wt_ltr(ui, RichText::new(*d).font(font(13.0)).color(pal.dim)));
                    ui.end_row();
                }
            });
            ui.add_space(12.0);
        };
        if screen.x < 860.0 {
            // (side by side they'd be cut off)
            LEFT.iter().chain(&RIGHT).for_each(|g| group(ui, g));
            return;
        }
        ui.columns(2, |cols| {
            for (ui, groups) in cols.iter_mut().zip([&LEFT[..], &RIGHT[..]]) {
                groups.iter().for_each(|g| group(ui, g));
            }
        });
    });
    ui.add_space(8.0);
}

/// `Conversation added to "Work".`
pub(crate) fn relabelled(n: usize, how: &str, label: &str) -> String {
    let what = if n == 1 { "Conversation".to_string() } else { format!("{} conversations", thousands(n as u32)) };
    format!("{what} {how} \"{label}\".")
}

/// The app's icon (src/icon.rs), the same picture as the exe, taskbar and notifications.
pub fn logo(ui: &egui::Ui, r: egui::Rect) {
    use egui::emath::GuiRounding;
    // in just the size it has on the screen: a bigger one made smaller would be blurry
    let ppp = ui.ctx().pixels_per_point();
    let r = r.round_to_pixels(ppp);
    let n = (r.width() * ppp).round().max(1.0) as usize;
    let key = Id::new(("app_logo_texture", n));
    let tex = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
        let img = egui::ColorImage::from_rgba_unmultiplied([n, n], &crate::icon::smooth(n));
        let t = ui.ctx().load_texture("app_logo", img, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(key, t.clone()));
        t
    });
    egui::Image::new((tex.id(), r.size())).paint_at(ui, r);
}
