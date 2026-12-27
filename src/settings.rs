//! Settings, shown in the main panel like Gmail's "See all settings".

use crate::app::{Act, App, Popup};
use crate::bidi::Tip;
use crate::config::{AfterAction, Density, NotifyMode, ThemePref};
use crate::model::LabelEdit;
use crate::theme::{font, icon};
use crate::widgets::{avatar, boxed, hline};
use egui::{Margin, RichText, vec2};

const THEMES_TAB: u8 = 6;

impl App {
    pub fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let before = serde_json::to_string(&self.s).unwrap_or_default();
        egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: 16, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Settings").font(font(22.0)).color(pal.text));
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for (i, name) in ["General", "Labels", "Inbox", "Accounts", "Filters and Blocked Addresses", "Notifications", "Themes"].iter().enumerate() {
                    const PAD: f32 = 16.0;
                    let on = self.settings_tab == i as u8;
                    let g = crate::bidi::no_wrap(ui.painter(), *name, crate::theme::medium(14.0), egui::Color32::PLACEHOLDER);
                    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 2.0 * PAD, 38.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, pal.hover);
                    }
                    ui.painter().galley(egui::pos2(r.left() + PAD, r.center().y - g.size().y / 2.0), g, if on { pal.accent } else { pal.dim });
                    if on {
                        let bar = egui::Rect::from_min_max(egui::pos2(r.left() + PAD - 2.0, r.bottom() - 3.0), egui::pos2(r.right() - PAD + 2.0, r.bottom()));
                        ui.painter().rect_filled(bar, egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, pal.accent);
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.settings_tab = i as u8;
                    }
                }
            });
            hline(ui, pal.line);
        });
        // each page starts at its top, however far the one before was scrolled
        let shown = (self.settings_tab, ui.ctx().cumulative_pass_nr());
        let before_it = ui.data_mut(|d| {
            let id = egui::Id::new("settings_shown");
            let was = d.get_temp::<(u8, u64)>(id);
            d.insert_temp(id, shown);
            was
        });
        let mut area = egui::ScrollArea::vertical().id_salt("settings").auto_shrink([false, false]);
        if before_it.is_none_or(|(tab, pass)| tab != shown.0 || pass + 2 < shown.1) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            // (the arrows, Page down, End…)
            let by = std::mem::take(&mut self.list_scroll);
            if by != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -by));
            }
            egui::Frame::new().inner_margin(Margin::symmetric(24, 12)).show(ui, |ui| {
                ui.set_max_width(820.0f32.min(ui.available_width()));
                match self.settings_tab {
                    0 => self.general_tab(ui),
                    1 => self.labels_tab(ui),
                    2 => self.inbox_tab(ui),
                    3 => self.accounts_tab(ui),
                    4 => self.filters_tab(ui),
                    THEMES_TAB => self.themes_tab(ui),
                    _ => self.notify_tab(ui),
                }
            });
        });
        // (it's there once it has been loaded)
        if !(self.settings_to.starts_with("Vacation") && self.vacation.as_ref().is_none_or(|v| v.loading)) {
            self.settings_to = "";
        }
        if serde_json::to_string(&self.s).unwrap_or_default() != before {
            self.s.save();
        }
    }

    pub(crate) fn row(&self, ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
        let pal = self.pal;
        let w = (ui.available_width() * 0.28).clamp(120.0, 220.0);
        let r = ui.horizontal_top(|ui| {
            // (top_down: beside each other they wouldn't wrap, and a long address would push the rest aside)
            ui.allocate_ui_with_layout(vec2(w, 24.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(w);
                ui.label(crate::bidi::wt(ui, RichText::new(label).strong().color(pal.text)));
            });
            ui.vertical(|ui| add(ui));
        });
        if self.settings_to == label {
            ui.scroll_to_rect(r.response.rect.expand(12.0), Some(egui::Align::Min));
        }
        ui.add_space(12.0);
        hline(ui, pal.line);
        ui.add_space(12.0);
    }

    /// The labels of the account on screen: which are listed at the left, and what can be done
    /// with them.
    fn labels_tab(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(a) = self.acct() else { return };
        let mut labels: Vec<crate::model::Label> = a.labels.iter().filter(|l| !l.system).cloned().collect();
        labels.sort_by_cached_key(|l| crate::model::label_order(&l.name));
        let me = a.info.email.clone();
        ui.label(crate::bidi::wt(ui, RichText::new(format!("The labels of {me}")).color(pal.dim)));
        ui.add_space(12.0);
        if crate::widgets::outline(ui, "Create new label", Some(icon::ADD), pal.faint, pal.text).clicked() {
            self.popup = Some(Popup::new_label("", "", vec![]));
        }
        ui.add_space(14.0);
        let w = ui.available_width();
        // name, shown in the list at the left, on the rows, what can be done (in a narrow window
        // that's under the name)
        let narrow = w < 640.0;
        let cols = if narrow { [0.0, 28.0, 28.0, w - 100.0] } else { [0.0, (w * 0.36).min(w - 430.0), (w * 0.62).min(w - 240.0), w * 0.84] };
        let cols = [cols[0], cols[1], cols[2], cols[3].min(w - 100.0)];
        let line = |ui: &mut egui::Ui, h: f32| {
            let (r, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
            ui.painter().hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0, pal.line));
            r
        };
        let r = line(ui, 34.0);
        let heads = ["Labels", if narrow { "" } else { "Show in label list" }, if narrow { "" } else { "Show in message list" }, "Actions"];
        for (x, t) in cols.iter().zip(heads) {
            crate::bidi::text(ui.painter(), egui::pos2(r.left() + x, r.center().y), egui::Align2::LEFT_CENTER, t, crate::theme::medium(13.0), pal.dim);
        }
        if labels.is_empty() {
            ui.add_space(14.0);
            ui.label(RichText::new("There are no labels yet.").color(pal.dim));
        }
        let depths = crate::model::label_depths(&labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>());
        for (l, (depth, own)) in labels.iter().zip(depths) {
            let r = line(ui, if narrow { 94.0 } else { 42.0 });
            let cy = r.top() + 21.0;
            let depth = depth as f32;
            let color = if l.color.is_some() { crate::theme::label_colors(l, &pal).0 } else { pal.dim };
            crate::bidi::text(ui.painter(), egui::pos2(r.left() + 10.0 + depth * 14.0, cy), egui::Align2::CENTER_CENTER, if l.color.is_some() { icon::LABEL_FILL } else { icon::LABEL }, crate::theme::icon_font(14.0), color);
            let x = r.left() + 28.0 + depth * 14.0;
            let g = crate::bidi::truncated(ui.painter(), &own, font(14.0), pal.text, r.left() + cols[if narrow { 3 } else { 1 }] - x - 12.0);
            ui.painter().galley(egui::pos2(x, cy - g.size().y / 2.0), g, pal.text);
            // the one that's chosen is plain text, the others are links, as in Gmail
            let mut x = r.left() + cols[1];
            let link = |ui: &mut egui::Ui, x: &mut f32, cy: f32, text: &str, id: &str, on: bool| {
                let g = crate::bidi::no_wrap(ui.painter(), text, if on { crate::theme::medium(13.0) } else { font(13.0) }, if on { pal.text } else { pal.link });
                let b = egui::Rect::from_min_size(egui::pos2(*x, cy - 13.0), vec2(g.size().x, 26.0));
                *x = b.right() + 16.0;
                let resp = ui.interact(b, egui::Id::new(("label_do", &l.id, id)), egui::Sense::click());
                if resp.hovered() && !on {
                    ui.painter().hline(b.x_range(), cy + g.size().y / 2.0, egui::Stroke::new(1.0, pal.link));
                }
                ui.painter().galley(egui::pos2(b.left(), cy - g.size().y / 2.0), g, pal.text);
                !on && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            };
            // (what a line is about is said in it when there's no column for it)
            let head = |ui: &mut egui::Ui, x: &mut f32, cy: f32, text: &str| {
                if narrow {
                    let g = crate::bidi::no_wrap(ui.painter(), text, font(13.0), pal.dim);
                    ui.painter().galley(egui::pos2(*x, cy - g.size().y / 2.0), g.clone(), pal.dim);
                    *x += g.size().x + 12.0;
                }
            };
            let at = cy + if narrow { 26.0 } else { 0.0 };
            head(ui, &mut x, at, "In label list:");
            for (v, t) in [("labelShow", "show"), ("labelHide", "hide"), ("labelShowIfUnread", "show if unread")] {
                if link(ui, &mut x, at, t, v, l.list_visibility == v || v == "labelShow" && l.list_visibility.is_empty()) {
                    self.acts.push(Act::EditLabel(l.id.clone(), LabelEdit::Show(v.into())));
                }
            }
            x = r.left() + cols[2];
            let at = cy + if narrow { 52.0 } else { 0.0 };
            head(ui, &mut x, at, "In message list:");
            for (on, t) in [(true, "show"), (false, "hide")] {
                if link(ui, &mut x, at, t, if on { "on rows" } else { "off rows" }, l.not_on_rows != on) {
                    self.acts.push(Act::EditLabel(l.id.clone(), LabelEdit::OnRows(on)));
                }
            }
            x = r.left() + cols[3];
            if link(ui, &mut x, cy, "remove", "remove", false) {
                self.remove_label(l);
            }
            if link(ui, &mut x, cy, "edit", "edit", false) {
                self.popup = self.acct().map(|a| Popup::edit_label(l, &a.labels));
            }
        }
        ui.add_space(16.0);
        ui.label(crate::bidi::wt(ui, RichText::new("Removing a label doesn't remove the messages with it. Right-click a label at the left to give it a color.").size(12.0).color(pal.faint)));
        ui.add_space(24.0);
    }

    fn general_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let dim = self.pal.dim;
        self.light_row(ui);
        let mut other = false;
        self.row(ui, "Colors:", |ui| {
            ui.horizontal(|ui| {
                ui.label(crate::theme::theme_name(&self.s.colors));
                ui.add_space(8.0);
                other = crate::widgets::link(ui, &self.pal, None, "Choose a theme").clicked();
            });
        });
        if other {
            self.settings_tab = THEMES_TAB;
        }
        let mut zoom = self.s.zoom;
        self.row(ui, "Zoom:", |ui| {
            ui.horizontal(|ui| {
                boxed(ui, |ui| egui::ComboBox::from_id_salt("zoom").height(520.0).selected_text(format!("{:.0}%", zoom * 100.0)).show_ui(ui, |ui| {
                    for p in [67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250] {
                        let z = p as f32 / 100.0;
                        if ui.selectable_label((zoom - z).abs() < 0.005, format!("{p}%")).clicked() {
                            zoom = z;
                        }
                    }
                }));
                ui.add(egui::Label::new(RichText::new("Makes everything bigger or smaller. Also Ctrl + plus, Ctrl + minus, and Ctrl + 0 to reset.").color(dim).size(12.0)).wrap());
            });
        });
        if (zoom - self.s.zoom).abs() > 0.001 {
            self.s.zoom = zoom;
            ctx.set_zoom_factor(zoom);
        }
        let mut d = self.s.density;
        self.row(ui, "Density:", |ui| {
            ui.horizontal_wrapped(|ui| {
                crate::widgets::radio_value(ui, &mut d, Density::Default, "Default");
                crate::widgets::radio_value(ui, &mut d, Density::Comfortable, "Comfortable");
                crate::widgets::radio_value(ui, &mut d, Density::Compact, "Compact");
            });
        });
        self.s.density = d;
        let mut pane = self.s.reading_pane;
        self.row(ui, "Reading pane:", |ui| {
            crate::widgets::radio_value(ui, &mut pane, false, "No split");
            crate::widgets::radio_value(ui, &mut pane, true, "Right of inbox");
        });
        self.s.reading_pane = pane;
        let mut size = self.s.page_size;
        self.row(ui, "Maximum page size:", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Show");
                boxed(ui, |ui| egui::ComboBox::from_id_salt("pagesize").selected_text(size.to_string()).show_ui(ui, |ui| {
                    for n in [10, 15, 20, 25, 50, 100] {
                        ui.selectable_value(&mut size, n, n.to_string());
                    }
                }));
                ui.label("conversations per page");
            });
        });
        if size != self.s.page_size {
            self.s.page_size = size;
            for a in &mut self.accts {
                a.lists.clear();
            }
            self.acts.push(Act::Refresh);
        }
        let mut undo = self.s.undo_send;
        self.row(ui, "Undo Send:", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Send cancellation period:");
                boxed(ui, |ui| egui::ComboBox::from_id_salt("undo").selected_text(undo.to_string()).show_ui(ui, |ui| {
                    for n in [0, 5, 10, 20, 30] {
                        ui.selectable_value(&mut undo, n, n.to_string());
                    }
                }));
                ui.label("seconds");
            });
        });
        self.s.undo_send = undo;
        let mut spell = self.s.spellcheck;
        let (dim, red) = (self.pal.dim, self.pal.red);
        self.row(ui, "Spelling:", |ui| {
            crate::widgets::radio_value(ui, &mut spell, true, "Underline misspelled words while writing");
            crate::widgets::radio_value(ui, &mut spell, false, "Off");
            ui.label(RichText::new("Uses Windows' spell checker (English, and Hebrew if Windows has it). Right-click a word for suggestions. Words you add go to Windows' dictionary, which Edge and Word use too.").color(dim).size(12.0));
            if spell && !crate::spell::available() {
                ui.label(RichText::new("Windows has no spell checker for English or Hebrew here. Add one in Settings > Time & language > Language & region > (language) > Language options > Spell checking.").color(red).size(12.0));
            }
        });
        self.s.spellcheck = spell;
        let mut images = self.s.images;
        self.row(ui, "Images:", |ui| {
            crate::widgets::radio_value(ui, &mut images, true, "Always display external images");
            crate::widgets::radio_value(ui, &mut images, false, "Ask before displaying external images");
        });
        self.s.images = images;
        self.downloads_row(ui);
        let mut hover = self.s.hover_actions;
        self.row(ui, "Hover actions:", |ui| {
            crate::widgets::radio_value(ui, &mut hover, true, "Enable hover actions");
            crate::widgets::radio_value(ui, &mut hover, false, "Disable hover actions");
        });
        self.s.hover_actions = hover;
        let mut snip = self.s.show_snippets;
        self.row(ui, "Snippets:", |ui| {
            crate::widgets::radio_value(ui, &mut snip, true, "Show snippets");
            crate::widgets::radio_value(ui, &mut snip, false, "No snippets");
        });
        self.s.show_snippets = snip;
        let mut chip = self.s.inbox_chip;
        self.row(ui, "Inbox label:", |ui| {
            crate::widgets::radio_value(ui, &mut chip, false, "Hide the \"Inbox\" label on conversations in All Mail, labels and search");
            crate::widgets::radio_value(ui, &mut chip, true, "Show it");
        });
        self.s.inbox_chip = chip;
        let mut marks = self.s.importance_markers;
        self.row(ui, "Importance markers:", |ui| {
            crate::widgets::radio_value(ui, &mut marks, false, "No markers");
            crate::widgets::radio_value(ui, &mut marks, true, "Show markers (the tag shapes before the senders, yellow when Gmail thinks a conversation is important)");
        });
        self.s.importance_markers = marks;
        let mut after = self.s.after_action;
        self.row(ui, "Auto-advance:", |ui| {
            ui.label("After archiving, deleting, etc. a conversation, go to:");
            crate::widgets::radio_value(ui, &mut after, AfterAction::Newer, "the next (newer) conversation");
            crate::widgets::radio_value(ui, &mut after, AfterAction::Older, "the previous (older) conversation");
            crate::widgets::radio_value(ui, &mut after, AfterAction::List, "back to the list");
        });
        self.s.after_action = after;
        let mut sa = self.s.send_archive;
        self.row(ui, "Send and Archive:", |ui| {
            crate::widgets::radio_value(ui, &mut sa, true, "Show \"Send & Archive\" button in reply");
            crate::widgets::radio_value(ui, &mut sa, false, "Hide \"Send & Archive\" button in reply");
        });
        self.s.send_archive = sa;
        let mut help = false;
        self.row(ui, "Keyboard shortcuts:", |ui| {
            help = crate::widgets::link(ui, &self.pal, None, "Show keyboard shortcuts").clicked();
        });
        if help {
            self.popup = Some(Popup::Help);
        }
        let me = self.me();
        if !me.is_empty() {
            let mut sig = self.s.signature.get(&me).cloned().unwrap_or_default();
            self.row(ui, "Signature:", |ui| {
                ui.label(crate::bidi::wt(ui, RichText::new(format!("Added to new messages from {me}")).color(self.pal.dim).size(12.0)));
                let w = ui.available_width().min(460.0);
                crate::edit::text_edit(ui, &mut sig, font(14.0), true, "signature", |t| t.desired_rows(4).desired_width(w).margin(Margin::symmetric(8, 6)));
            });
            if sig.trim().is_empty() {
                self.s.signature.remove(&me);
            } else {
                self.s.signature.insert(me, sig);
            }
        }
        self.vacation_row(ui);
    }

    /// Light or dark.
    fn light_row(&mut self, ui: &mut egui::Ui) {
        let mut theme = self.s.theme;
        self.row(ui, "Theme:", |ui| {
            ui.horizontal_wrapped(|ui| {
                crate::widgets::radio_value(ui, &mut theme, ThemePref::System, "Same as Windows");
                crate::widgets::radio_value(ui, &mut theme, ThemePref::Light, "Light");
                crate::widgets::radio_value(ui, &mut theme, ThemePref::Dark, "Dark");
            });
        });
        if theme != self.s.theme {
            self.s.theme = theme;
            ui.ctx().set_theme(match theme {
                ThemePref::System => egui::ThemePreference::System,
                ThemePref::Light => egui::ThemePreference::Light,
                ThemePref::Dark => egui::ThemePreference::Dark,
            });
        }
    }

    /// All the colors there are, each with a small picture of the window in them.
    fn themes_tab(&mut self, ui: &mut egui::Ui) {
        self.light_row(ui);
        let pal = self.pal;
        ui.label(RichText::new("Each theme has a light and a dark version, picked by the setting above.").color(pal.dim).size(12.0));
        let mut chosen = None;
        for (group, looks) in crate::theme::THEMES {
            ui.add_space(14.0);
            ui.label(RichText::new(group).font(crate::theme::medium(16.0)).color(pal.text));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
                for look in looks {
                    if theme_card(ui, look, pal.dark, self.s.colors == look.id, pal.accent).clicked() {
                        chosen = Some(look.id);
                    }
                }
            });
        }
        ui.add_space(24.0);
        if let Some(id) = chosen.filter(|id| self.s.colors != *id) {
            self.s.colors = id.to_string();
            crate::theme::setup_style(ui.ctx(), id);
            self.pal = crate::theme::pal(pal.dark, id);
        }
    }

    fn inbox_tab(&mut self, ui: &mut egui::Ui) {
        let me = self.me();
        let mut tabs = self.s.tabs(&me);
        self.row(ui, "Inbox type:", |ui| {
            crate::widgets::radio_value(ui, &mut tabs, false, "One inbox, no tabs (default)");
            crate::widgets::radio_value(ui, &mut tabs, true, "Primary, Promotions, Social, Updates tabs");
            ui.label(crate::bidi::wt(ui, RichText::new(format!("For {me}")).color(self.pal.dim).size(12.0)));
        });
        if tabs != self.s.tabs(&me) {
            self.s.no_tabs.insert(me.clone(), !tabs);
            if let Some(a) = self.acct_mut() {
                a.lists.remove(&crate::mail::Folder::Inbox);
            }
            // (what's behind the settings, for when they're left)
            if matches!(self.folder, crate::mail::Folder::Inbox | crate::mail::Folder::Tab(_)) {
                self.folder = crate::mail::Folder::Inbox;
                self.load_list(0, false);
            }
            let c = self.cur;
            self.load_labels(c);
        }
        let (mut last, dim) = (self.s.start_in_last, self.pal.dim);
        self.row(ui, "Start with:", |ui| {
            crate::widgets::radio_value(ui, &mut last, true, "The inbox you were in last (All inboxes, All Mail or Inbox)");
            crate::widgets::radio_value(ui, &mut last, false, "All Mail");
            ui.label(RichText::new("A click on \"gmail-rs\" at the top left goes there, too.").color(dim).size(12.0));
        });
        self.s.start_in_last = last;
    }

    fn accounts_tab(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.label(RichText::new("Signed-in accounts").strong().color(pal.text));
        ui.add_space(8.0);
        let rows: Vec<(usize, crate::config::AccountInfo, Option<String>)> = self.accts.iter().enumerate().map(|(i, a)| (i, a.info.clone(), a.error.clone())).collect();
        // (in a narrow window what can be done goes under the address)
        let narrow = ui.available_width() < 580.0;
        for (i, info, err) in rows {
            let mut links = vec![("Sign out", Act::SignOut(i)), ("Sign in again", Act::SignInAs(info.email.clone()))];
            if i != self.cur {
                links.push(("Switch", Act::Switch(i)));
            }
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), egui::Sense::hover());
                avatar(ui, &mut self.images, r, &info.name, &info.email, &info.picture);
                ui.vertical(|ui| {
                    ui.label(crate::bidi::wt(ui, RichText::new(&info.name).strong().color(pal.text)));
                    ui.label(crate::bidi::wt(ui, RichText::new(&info.email).color(pal.dim)));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(crate::bidi::wt(ui, RichText::new(format!("Send mail as: {}", info.sender().name)).color(pal.dim).size(12.0)));
                        if crate::widgets::link(ui, &pal, None, "Edit info").clicked() {
                            let own = info.sent_name.is_empty() && !info.name.is_empty();
                            self.popup = Some(Popup::SentName { acct: info.email.clone(), own, name: info.sent_name.clone() });
                        }
                    });
                    if let Some(e) = err {
                        ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red).size(12.0)));
                    }
                    if narrow {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 20.0;
                            for (name, act) in links.drain(..).rev() {
                                if crate::widgets::link(ui, &pal, None, name).clicked() {
                                    self.acts.push(act);
                                }
                            }
                        });
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 20.0;
                    for (name, act) in links.drain(..) {
                        if crate::widgets::link(ui, &pal, None, name).clicked() {
                            self.acts.push(act);
                        }
                    }
                    ui.label(crate::bidi::wt(ui, RichText::new(format!("Ctrl+{}", i + 1)).color(pal.faint).size(12.0)));
                });
            });
            ui.add_space(8.0);
            hline(ui, pal.line);
            ui.add_space(8.0);
        }
        if self.signing_in.is_some() {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Finish signing in with your browser…").color(pal.text));
                ui.add_space(8.0);
                if crate::widgets::link(ui, &pal, None, "Cancel").clicked() {
                    self.cancel_sign_in();
                }
            });
        } else if crate::widgets::link(ui, &pal, Some(icon::ADD), "Add another account").clicked() {
            self.acts.push(Act::SignIn);
        }
        if let Some(e) = &self.sign_in_error {
            ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red)));
        }
    }

    fn notify_tab(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut on = self.s.notifications;
        self.row(ui, "Desktop notifications:", |ui| {
            crate::widgets::check(ui, &mut on, "Show notifications for new mail, even when this window is closed");
            ui.label(RichText::new("A small helper (in the tray, near the clock) checks every account every few seconds. It starts with Windows.").color(pal.dim).size(12.0));
            if crate::widgets::link(ui, &pal, None, "Send a test notification").clicked() {
                crate::notify::test_notification();
            }
        });
        if on != self.s.notifications {
            self.s.notifications = on;
            self.s.save();
            if crate::sys::headless() {
                // (tests leave the user's helper alone)
            } else if on {
                crate::notify::set_autostart(true);
                crate::notify::start_agent();
            } else {
                crate::notify::adjust(&self.s);
            }
        }
        let mut sound = self.s.notify_sound;
        let mut def = self.s.sound.clone();
        self.row(ui, "Sound:", |ui| {
            crate::widgets::check(ui, &mut sound, "Play a sound for new mail");
            ui.add_enabled_ui(sound, |ui| {
                sound_combo(ui, &pal, "Default sound:", "sound_default", &mut def, None);
                ui.label(RichText::new("Each account below can have its own sound, so you can tell them apart without looking.").color(pal.dim).size(12.0));
            });
        });
        self.s.notify_sound = sound;
        self.s.sound = def.clone();
        let emails: Vec<String> = self.accts.iter().map(|a| a.info.email.clone()).collect();
        for e in emails {
            let mut m = self.s.notify_mode(&e);
            let mut own = self.s.account_sound.get(&e).cloned().unwrap_or_default();
            self.row(ui, &e, |ui| {
                for mode in [NotifyMode::All, NotifyMode::Primary, NotifyMode::Important, NotifyMode::Off] {
                    crate::widgets::radio_value(ui, &mut m, mode, mode.label());
                }
                ui.add_enabled_ui(sound && m != NotifyMode::Off, |ui| {
                    sound_combo(ui, &pal, "Sound:", &format!("sound_{e}"), &mut own, Some(&def));
                });
            });
            if own.is_empty() {
                self.s.account_sound.remove(&e);
            } else {
                self.s.account_sound.insert(e.clone(), own);
            }
            if m != self.s.notify_mode(&e) {
                self.s.notify.insert(e, m);
                self.s.save();
                if !crate::sys::headless() {
                    crate::notify::poke_agent();
                }
            }
        }
    }
}

/// A sound menu with a play button. `inherit` is the default sound, for accounts: the empty id
/// means "same as the default".
fn sound_combo(ui: &mut egui::Ui, pal: &crate::theme::Pal, label: &str, salt: &str, cur: &mut String, inherit: Option<&str>) {
    // (narrow: what it's for is above it)
    if ui.available_width() < 420.0 {
        ui.label(label);
        ui.horizontal(|ui| sound_list(ui, pal, salt, cur, inherit));
    } else {
        ui.horizontal(|ui| {
            ui.label(label);
            sound_list(ui, pal, salt, cur, inherit);
        });
    }
}

fn sound_list(ui: &mut egui::Ui, pal: &crate::theme::Pal, salt: &str, cur: &mut String, inherit: Option<&str>) {
    use crate::sounds;
    let dim = pal.dim;
    let same = |d: &str| format!("Same as default ({})", sounds::name(d));
    let shown = match inherit {
        Some(d) if cur.is_empty() => same(d),
        _ if cur.is_empty() => sounds::name(sounds::DEFAULT),
        _ => sounds::name(cur),
    };
    let mut pick = false;
    // (room for "Play" beside it; a list box only gets wider than what it's told, so the text is shortened here)
    let w = 260.0f32.min(ui.available_width() - 86.0).max(120.0);
    let shown = crate::bidi::truncated(ui.painter(), &shown, crate::theme::font(14.0), pal.text, w - 40.0);
    boxed(ui, |ui| egui::ComboBox::from_id_salt(salt).selected_text(shown).width(w).height(520.0).show_ui(ui, |ui| {
        ui.spacing_mut().button_padding.y = 3.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = 26.0;
        if let Some(d) = inherit {
            if ui.selectable_value(cur, String::new(), same(d)).clicked() {
                sounds::play(d);
            }
        }
        ui.selectable_value(cur, sounds::NONE.to_string(), "No sound");
        for g in sounds::groups() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(g.name).size(11.0).strong().color(dim));
            });
            for c in &g.items {
                if ui.selectable_value(cur, c.id.clone(), &c.name).clicked() {
                    sounds::play(&c.id);
                }
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("Your own").size(11.0).strong().color(dim));
        });
        if cur.starts_with("file:") {
            let c = cur.clone();
            ui.selectable_value(cur, c.clone(), crate::bidi::wt(ui, sounds::name(&c)));
        }
        if ui.selectable_label(false, "Choose a .wav file…").clicked() {
            pick = true;
        }
    }));
    if pick {
        if let Some(p) = crate::sys::pick_wav() {
            *cur = format!("file:{}", p.display());
            sounds::play(cur);
        }
    }
    let now = match (cur.is_empty(), inherit) {
        (true, Some(d)) => d.to_string(),
        (true, None) => sounds::DEFAULT.to_string(),
        _ => cur.clone(),
    };
    ui.add_space(8.0);
    ui.add_enabled_ui(now != sounds::NONE, |ui| {
        if crate::widgets::link(ui, pal, Some(icon::PLAY), "Play").tip("Listen to it").clicked() {
            sounds::play(&now);
        }
    });
}

/// A small picture of the window in a theme: background, side bar, list rows, search, accent.
fn theme_card(ui: &mut egui::Ui, look: &crate::theme::Look, dark: bool, on: bool, ring: egui::Color32) -> egui::Response {
    use egui::{CornerRadius, Rect, Sense, Stroke, pos2};
    let (r, resp) = ui.allocate_exact_size(vec2(122.0, 100.0), Sense::click());
    if !ui.is_rect_visible(r) {
        return resp;
    }
    let p = crate::theme::pal(dark, look.id);
    let pic = Rect::from_min_size(r.min, vec2(r.width(), 76.0));
    let painter = ui.painter();
    if p.sweeps() {
        let at = p.ground.colors();
        painter.add(crate::ground::painted(pic, 10, painter.pixels_per_point(), |q| at((q.x - pic.left()) / pic.width(), (q.y - pic.top()) / pic.height())));
    } else {
        painter.rect_filled(pic, 10.0, p.bg);
    }
    let bar = |x: f32, y: f32, w: f32, h: f32, c: egui::Color32| {
        painter.rect_filled(Rect::from_min_size(pic.min + vec2(x, y), vec2(w, h)), CornerRadius::same((h / 2.0).ceil() as u8), c);
    };
    // side bar: compose button + selected item
    crate::ground::bar(painter, Rect::from_min_size(pic.min + vec2(8.0, 8.0), vec2(27.0, 11.0)), 4, p.compose_btn().0);
    bar(6.0, 26.0, 32.0, 8.0, p.here);
    for i in 0..4 {
        bar(10.0, 40.0 + i as f32 * 8.0, 22.0, 3.0, if p.sweeps() { p.dim.gamma_multiply(0.75) } else { p.faint });
    }
    // search bar and the list panel
    bar(44.0, 7.0, 54.0, 11.0, p.boxed);
    painter.circle_filled(pos2(pic.right() - 12.0, pic.top() + 12.5), 5.5, p.accent);
    let list = Rect::from_min_max(pic.min + vec2(44.0, 24.0), pic.max - vec2(6.0, 6.0));
    painter.rect_filled(list, CornerRadius::same(5), p.sheet);
    for i in 0..5 {
        let unread = i % 2 == 0;
        bar(50.0, 29.0 + i as f32 * 8.5, if unread { 46.0 } else { 38.0 }, 4.0, if unread { p.text } else { p.faint });
    }
    painter.rect_stroke(pic, CornerRadius::same(10), if on { Stroke::new(3.0, ring) } else if crate::widgets::lit(&resp) { Stroke::new(2.0, ring.gamma_multiply(0.6)) } else { Stroke::new(1.0, p.line) }, egui::StrokeKind::Outside);
    let txt = ui.visuals().widgets.noninteractive.fg_stroke.color;
    painter.text(pos2(r.center().x, pic.bottom() + 13.0), egui::Align2::CENTER_CENTER, look.name, crate::theme::font(13.0), if on { ring } else { txt });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
