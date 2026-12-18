//! Settings, shown in the main panel like Gmail's "See all settings".

use crate::app::{Act, App, Popup};
use crate::config::{AfterAction, Density, NotifyMode, ThemePref};
use crate::theme::{font, icon};
use crate::widgets::{avatar, hline};
use egui::{Margin, RichText, vec2};

impl App {
    pub fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let before = serde_json::to_string(&self.s).unwrap_or_default();
        egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: 16, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Settings").font(font(22.0)).color(pal.text));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (i, name) in ["General", "Inbox", "Accounts", "Notifications"].iter().enumerate() {
                    let on = self.settings_tab == i as u8;
                    let r = ui.add(egui::Button::new(crate::bidi::wt(ui, RichText::new(*name).color(if on { pal.accent } else { pal.dim }).strong())).frame(false).min_size(vec2(90.0, 36.0)));
                    if on {
                        ui.painter().hline(r.rect.x_range(), r.rect.bottom(), egui::Stroke::new(3.0, pal.accent));
                    }
                    if r.clicked() {
                        self.settings_tab = i as u8;
                    }
                }
            });
            hline(ui, pal.line);
        });
        egui::ScrollArea::vertical().id_salt("settings").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(24, 12)).show(ui, |ui| {
                ui.set_max_width(820.0);
                match self.settings_tab {
                    0 => self.general_tab(ui),
                    1 => self.inbox_tab(ui),
                    2 => self.accounts_tab(ui),
                    _ => self.notify_tab(ui),
                }
            });
        });
        if serde_json::to_string(&self.s).unwrap_or_default() != before {
            self.s.save();
        }
    }

    fn row(&self, ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
        let pal = self.pal;
        ui.horizontal_top(|ui| {
            ui.allocate_ui(vec2(220.0, 24.0), |ui| {
                ui.set_width(220.0);
                ui.label(crate::bidi::wt(ui, RichText::new(label).strong().color(pal.text)));
            });
            ui.vertical(|ui| add(ui));
        });
        ui.add_space(12.0);
        hline(ui, pal.line);
        ui.add_space(12.0);
    }

    fn general_tab(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut theme = self.s.theme;
        self.row(ui, "Theme:", |ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut theme, ThemePref::System, "Same as Windows");
                ui.radio_value(&mut theme, ThemePref::Light, "Light");
                ui.radio_value(&mut theme, ThemePref::Dark, "Dark");
            });
        });
        if theme != self.s.theme {
            self.s.theme = theme;
            ctx.set_theme(match theme {
                ThemePref::System => egui::ThemePreference::System,
                ThemePref::Light => egui::ThemePreference::Light,
                ThemePref::Dark => egui::ThemePreference::Dark,
            });
        }
        let mut d = self.s.density;
        self.row(ui, "Density:", |ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut d, Density::Default, "Default");
                ui.radio_value(&mut d, Density::Comfortable, "Comfortable");
                ui.radio_value(&mut d, Density::Compact, "Compact");
            });
        });
        self.s.density = d;
        let mut pane = self.s.reading_pane;
        self.row(ui, "Reading pane:", |ui| {
            ui.radio_value(&mut pane, false, "No split");
            ui.radio_value(&mut pane, true, "Right of inbox");
        });
        self.s.reading_pane = pane;
        let mut size = self.s.page_size;
        self.row(ui, "Maximum page size:", |ui| {
            ui.horizontal(|ui| {
                ui.label("Show");
                egui::ComboBox::from_id_salt("pagesize").selected_text(size.to_string()).show_ui(ui, |ui| {
                    for n in [10, 15, 20, 25, 50, 100] {
                        ui.selectable_value(&mut size, n, n.to_string());
                    }
                });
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
            ui.horizontal(|ui| {
                ui.label("Send cancellation period:");
                egui::ComboBox::from_id_salt("undo").selected_text(undo.to_string()).show_ui(ui, |ui| {
                    for n in [0, 5, 10, 20, 30] {
                        ui.selectable_value(&mut undo, n, n.to_string());
                    }
                });
                ui.label("seconds");
            });
        });
        self.s.undo_send = undo;
        let mut images = self.s.images;
        self.row(ui, "Images:", |ui| {
            ui.radio_value(&mut images, true, "Always display external images");
            ui.radio_value(&mut images, false, "Ask before displaying external images");
        });
        self.s.images = images;
        let mut hover = self.s.hover_actions;
        self.row(ui, "Hover actions:", |ui| {
            ui.radio_value(&mut hover, true, "Enable hover actions");
            ui.radio_value(&mut hover, false, "Disable hover actions");
        });
        self.s.hover_actions = hover;
        let mut snip = self.s.show_snippets;
        self.row(ui, "Snippets:", |ui| {
            ui.radio_value(&mut snip, true, "Show snippets");
            ui.radio_value(&mut snip, false, "No snippets");
        });
        self.s.show_snippets = snip;
        let mut chip = self.s.inbox_chip;
        self.row(ui, "Inbox label:", |ui| {
            ui.radio_value(&mut chip, false, "Hide the \"Inbox\" label on conversations in All Mail, labels and search");
            ui.radio_value(&mut chip, true, "Show it");
        });
        self.s.inbox_chip = chip;
        let mut marks = self.s.importance_markers;
        self.row(ui, "Importance markers:", |ui| {
            ui.radio_value(&mut marks, false, "No markers");
            ui.radio_value(&mut marks, true, "Show markers (the tag shapes before the senders, yellow when Gmail thinks a conversation is important)");
        });
        self.s.importance_markers = marks;
        let mut after = self.s.after_action;
        self.row(ui, "Auto-advance:", |ui| {
            ui.label("After archiving, deleting, etc. a conversation, go to:");
            ui.radio_value(&mut after, AfterAction::Newer, "the next (newer) conversation");
            ui.radio_value(&mut after, AfterAction::Older, "the previous (older) conversation");
            ui.radio_value(&mut after, AfterAction::List, "back to the list");
        });
        self.s.after_action = after;
        let mut help = false;
        self.row(ui, "Keyboard shortcuts:", |ui| {
            help = ui.button("Show keyboard shortcuts").clicked();
        });
        if help {
            self.popup = Some(Popup::Help);
        }
        let me = self.me();
        if !me.is_empty() {
            let mut sig = self.s.signature.get(&me).cloned().unwrap_or_default();
            self.row(ui, "Signature:", |ui| {
                ui.label(crate::bidi::wt(ui, RichText::new(format!("Added to new messages from {me}")).color(self.pal.dim).size(12.0)));
                ui.add(egui::TextEdit::multiline(&mut sig).desired_rows(4).desired_width(460.0));
            });
            if sig.trim().is_empty() {
                self.s.signature.remove(&me);
            } else {
                self.s.signature.insert(me, sig);
            }
        }
    }

    fn inbox_tab(&mut self, ui: &mut egui::Ui) {
        let me = self.me();
        let mut tabs = self.s.tabs(&me);
        self.row(ui, "Inbox type:", |ui| {
            ui.radio_value(&mut tabs, false, "One inbox, no tabs (default)");
            ui.radio_value(&mut tabs, true, "Primary, Promotions, Social, Updates tabs");
            ui.label(crate::bidi::wt(ui, RichText::new(format!("For {me}")).color(self.pal.dim).size(12.0)));
        });
        if tabs != self.s.tabs(&me) {
            self.s.no_tabs.insert(me.clone(), !tabs);
            if let Some(a) = self.acct_mut() {
                a.lists.remove(&crate::mail::Folder::Inbox);
            }
            self.acts.push(Act::Go(crate::mail::Folder::Inbox));
            let c = self.cur;
            self.load_labels(c);
        }
    }

    fn accounts_tab(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.label(RichText::new("Signed-in accounts").strong().color(pal.text));
        ui.add_space(8.0);
        let rows: Vec<(usize, crate::config::AccountInfo, Option<String>)> = self.accts.iter().enumerate().map(|(i, a)| (i, a.info.clone(), a.error.clone())).collect();
        for (i, info, err) in rows {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), egui::Sense::hover());
                avatar(ui, &mut self.images, r, &info.name, &info.email, &info.picture);
                ui.vertical(|ui| {
                    ui.label(crate::bidi::wt(ui, RichText::new(&info.name).strong().color(pal.text)));
                    ui.label(crate::bidi::wt(ui, RichText::new(&info.email).color(pal.dim)));
                    if let Some(e) = err {
                        ui.label(crate::bidi::wt(ui, RichText::new(e).color(pal.red).size(12.0)));
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Sign out").clicked() {
                        self.popup = Some(Popup::Confirm { text: format!("Sign out of {}?", info.email), act: Act::SignOut(i) });
                    }
                    if ui.button("Sign in again").clicked() {
                        self.acts.push(Act::SignIn);
                    }
                    if i != self.cur && ui.button("Switch").clicked() {
                        self.acts.push(Act::Switch(i));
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
                if ui.button("Cancel").clicked() {
                    self.cancel_sign_in();
                }
            });
        } else if ui.button(crate::bidi::wt(ui, format!("{}  Add another account", icon::ADD))).clicked() {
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
            ui.checkbox(&mut on, "Show notifications for new mail, even when this window is closed");
            ui.label(RichText::new("A small helper (in the tray, near the clock) checks every account about every 30 seconds. It starts with Windows.").color(pal.dim).size(12.0));
            if ui.button("Send a test notification").clicked() {
                crate::notify::test_notification();
            }
        });
        if on != self.s.notifications {
            self.s.notifications = on;
            self.s.save();
            crate::notify::set_autostart(on);
            if on {
                crate::notify::start_agent();
            } else {
                crate::notify::stop_agent();
            }
        }
        let mut sound = self.s.notify_sound;
        self.row(ui, "Sound:", |ui| {
            ui.checkbox(&mut sound, "Play the Windows notification sound");
        });
        self.s.notify_sound = sound;
        let emails: Vec<String> = self.accts.iter().map(|a| a.info.email.clone()).collect();
        for e in emails {
            let mut m = self.s.notify_mode(&e);
            self.row(ui, &e, |ui| {
                for mode in [NotifyMode::All, NotifyMode::Primary, NotifyMode::Important, NotifyMode::Off] {
                    ui.radio_value(&mut m, mode, mode.label());
                }
            });
            if m != self.s.notify_mode(&e) {
                self.s.notify.insert(e, m);
                self.s.save();
                crate::notify::poke_agent();
            }
        }
    }
}
