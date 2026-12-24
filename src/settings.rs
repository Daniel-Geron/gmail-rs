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
        let mut colors = self.s.colors.clone();
        let dark = self.pal.dark;
        let accent = self.pal.accent;
        let dim = self.pal.dim;
        self.row(ui, "Colors:", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
                for (id, name, _, _) in crate::theme::THEMES {
                    if theme_card(ui, id, name, dark, colors == id, accent).clicked() {
                        colors = id.to_string();
                    }
                }
            });
            ui.label(RichText::new("Each theme has a light and a dark version, picked by the setting above.").color(dim).size(12.0));
        });
        if colors != self.s.colors {
            self.s.colors = colors;
            crate::theme::setup_style(&ctx, &self.s.colors);
            self.pal = crate::theme::pal(dark, &self.s.colors);
        }
        let mut zoom = self.s.zoom;
        self.row(ui, "Zoom:", |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("zoom").height(520.0).selected_text(format!("{:.0}%", zoom * 100.0)).show_ui(ui, |ui| {
                    for p in [67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250] {
                        let z = p as f32 / 100.0;
                        if ui.selectable_label((zoom - z).abs() < 0.005, format!("{p}%")).clicked() {
                            zoom = z;
                        }
                    }
                });
                ui.label(RichText::new("Makes everything bigger or smaller. Also Ctrl + plus, Ctrl + minus, and Ctrl + 0 to reset.").color(dim).size(12.0));
            });
        });
        if (zoom - self.s.zoom).abs() > 0.001 {
            self.s.zoom = zoom;
            ctx.set_zoom_factor(zoom);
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
        let mut spell = self.s.spellcheck;
        let (dim, red) = (self.pal.dim, self.pal.red);
        self.row(ui, "Spelling:", |ui| {
            ui.radio_value(&mut spell, true, "Underline misspelled words while writing");
            ui.radio_value(&mut spell, false, "Off");
            ui.label(RichText::new("Uses Windows' spell checker (English, and Hebrew if Windows has it). Right-click a word for suggestions. Words you add go to Windows' dictionary, which Edge and Word use too.").color(dim).size(12.0));
            if spell && !crate::spell::available() {
                ui.label(RichText::new("Windows has no spell checker for English or Hebrew here. Add one in Settings > Time & language > Language & region > (language) > Language options > Spell checking.").color(red).size(12.0));
            }
        });
        self.s.spellcheck = spell;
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
                        self.popup = Some(Popup::Confirm { text: format!("Sign out of {}?", info.email), ok: "Sign out".into(), act: Act::SignOut(i) });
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
        let mut def = self.s.sound.clone();
        self.row(ui, "Sound:", |ui| {
            ui.checkbox(&mut sound, "Play a sound for new mail");
            ui.add_enabled_ui(sound, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Default sound:");
                    sound_combo(ui, pal.dim, "sound_default", &mut def, None);
                });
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
                    ui.radio_value(&mut m, mode, mode.label());
                }
                ui.add_enabled_ui(sound && m != NotifyMode::Off, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Sound:");
                        sound_combo(ui, pal.dim, &format!("sound_{e}"), &mut own, Some(&def));
                    });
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
                crate::notify::poke_agent();
            }
        }
    }
}

/// A sound menu with a play button. `inherit` is the default sound, for accounts: the empty id
/// means "same as the default".
fn sound_combo(ui: &mut egui::Ui, dim: egui::Color32, salt: &str, cur: &mut String, inherit: Option<&str>) {
    use crate::sounds;
    let same = |d: &str| format!("Same as default ({})", sounds::name(d));
    let shown = match inherit {
        Some(d) if cur.is_empty() => same(d),
        _ if cur.is_empty() => sounds::name(sounds::DEFAULT),
        _ => sounds::name(cur),
    };
    let mut pick = false;
    egui::ComboBox::from_id_salt(salt).selected_text(crate::bidi::wt(ui, shown)).width(260.0).height(520.0).show_ui(ui, |ui| {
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
        if ui.selectable_label(false, "Choose a .wav fileâ€¦").clicked() {
            pick = true;
        }
    });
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
    if ui.add_enabled(now != sounds::NONE, egui::Button::new(format!("{}  Play", icon::PLAY))).on_hover_text("Listen to it").clicked() {
        sounds::play(&now);
    }
}

/// A small picture of the window in a theme: background, side bar, list rows, search, accent.
fn theme_card(ui: &mut egui::Ui, id: &str, name: &str, dark: bool, on: bool, ring: egui::Color32) -> egui::Response {
    use egui::{CornerRadius, Rect, Sense, Stroke, pos2};
    let p = crate::theme::pal(dark, id);
    let (r, resp) = ui.allocate_exact_size(vec2(112.0, 92.0), Sense::click());
    let pic = Rect::from_min_size(r.min, vec2(112.0, 68.0));
    let painter = ui.painter();
    painter.rect_filled(pic, CornerRadius::same(10), p.bg);
    // side bar: compose button + selected item
    painter.rect_filled(Rect::from_min_size(pic.min + vec2(8.0, 8.0), vec2(26.0, 10.0)), CornerRadius::same(4), p.compose);
    painter.rect_filled(Rect::from_min_size(pic.min + vec2(6.0, 24.0), vec2(30.0, 7.0)), CornerRadius::same(4), p.nav_on);
    for i in 0..3 {
        painter.rect_filled(Rect::from_min_size(pic.min + vec2(10.0, 36.0 + i as f32 * 8.0), vec2(20.0, 3.0)), CornerRadius::same(2), p.faint);
    }
    // search bar and the list panel
    painter.rect_filled(Rect::from_min_size(pic.min + vec2(42.0, 7.0), vec2(48.0, 10.0)), CornerRadius::same(5), p.search);
    painter.circle_filled(pos2(pic.right() - 11.0, pic.top() + 12.0), 5.0, p.accent);
    let list = Rect::from_min_max(pic.min + vec2(42.0, 22.0), pic.max - vec2(6.0, 6.0));
    painter.rect_filled(list, CornerRadius::same(5), p.panel);
    for i in 0..4 {
        let y = list.top() + 5.0 + i as f32 * 9.0;
        let unread = i % 2 == 0;
        painter.rect_filled(Rect::from_min_size(pos2(list.left() + 5.0, y), vec2(if unread { 40.0 } else { 34.0 }, 4.0)), CornerRadius::same(2), if unread { p.text } else { p.faint });
    }
    painter.rect_stroke(pic, CornerRadius::same(10), if on { Stroke::new(3.0, ring) } else if resp.hovered() { Stroke::new(2.0, p.line.gamma_multiply(1.5)) } else { Stroke::new(1.0, p.line) }, egui::StrokeKind::Outside);
    let style = ui.style();
    let txt = style.visuals.widgets.noninteractive.fg_stroke.color;
    painter.text(pos2(r.center().x, pic.bottom() + 12.0), egui::Align2::CENTER_CENTER, name, crate::theme::font(13.0), if on { ring } else { txt });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
