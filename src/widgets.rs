//! Small drawing helpers shared by the views: round icon buttons, pills, avatars, chips.

use crate::images::Images;
use crate::bidi::Tip;
use crate::theme::{avatar_color, bold, font, icon_font};
use egui::{Align2, Color32, CornerRadius, Rect, Response, Sense, Ui, vec2};

/// A round icon button with a hover circle, like Gmail's toolbar buttons.
pub fn icon_btn(ui: &mut Ui, icon: &str, tip: &str, size: f32, color: Color32) -> Response {
    let d = (size * 2.0).max(28.0);
    let (r, resp) = ui.allocate_exact_size(vec2(d, d), Sense::click());
    let hover = ui.visuals().widgets.hovered.bg_fill;
    if resp.hovered() {
        ui.painter().circle_filled(r.center(), d / 2.0, hover);
    }
    crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, icon, icon_font(size), color);
    if !tip.is_empty() {
        resp.tip(tip)
    } else {
        resp
    }
}

/// Same, at a given spot.
pub fn icon_at(ui: &mut Ui, r: Rect, id: egui::Id, icon: &str, tip: &str, size: f32, color: Color32, hover: Color32) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    if resp.hovered() {
        ui.painter().circle_filled(r.center(), r.width().min(r.height()) / 2.0, hover);
    }
    crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, icon, icon_font(size), color);
    if tip.is_empty() { resp } else { resp.tip(tip) }
}

/// A filled rounded button ("Send", "Reply").
pub fn pill(ui: &mut Ui, text: &str, icon: Option<&str>, fill: Color32, color: Color32) -> Response {
    let galley = crate::bidi::no_wrap(ui.painter(), text.to_string(), bold(14.0), color);
    let iw = if icon.is_some() { 26.0 } else { 0.0 };
    let w = galley.size().x + 40.0 + iw;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let f = if resp.hovered() { fill.gamma_multiply(0.92) } else { fill };
    ui.painter().rect_filled(r, CornerRadius::same(18), f);
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(18), Color32::from_white_alpha(10));
    }
    let mut x = r.left() + 20.0;
    if let Some(i) = icon {
        crate::bidi::text(ui.painter(), egui::pos2(x + 8.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(15.0), color);
        x += iw;
    }
    ui.painter().galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// An outlined rounded button (Reply / Forward under a conversation).
pub fn outline(ui: &mut Ui, text: &str, icon: Option<&str>, stroke: Color32, color: Color32) -> Response {
    let galley = crate::bidi::no_wrap(ui.painter(), text.to_string(), font(14.0), color);
    let iw = if icon.is_some() { 26.0 } else { 0.0 };
    let w = galley.size().x + 36.0 + iw;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(18), ui.visuals().widgets.hovered.bg_fill);
    }
    ui.painter().rect_stroke(r.shrink(0.5), CornerRadius::same(18), egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let mut x = r.left() + 18.0;
    if let Some(i) = icon {
        crate::bidi::text(ui.painter(), egui::pos2(x + 8.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(15.0), color);
        x += iw;
    }
    ui.painter().galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// A round avatar: the profile picture if there is one, else the first letter on a color.
pub fn avatar(ui: &Ui, images: &mut Images, r: Rect, name: &str, email: &str, picture: &str) {
    let rad = r.width().min(r.height()) / 2.0;
    if !picture.is_empty() {
        if let Some((t, _)) = images.get(picture) {
            egui::Image::new((t.id(), r.size())).corner_radius(CornerRadius::same(rad as u8)).paint_at(ui, r);
            return;
        }
    }
    let key = if name.is_empty() { email } else { name };
    let letter = key.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "?".into());
    ui.painter().circle_filled(r.center(), rad, avatar_color(email));
    crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, letter, font(rad * 1.05), Color32::WHITE);
}

/// A search filter chip ("Is unread", "Any time ▾"): outlined, tinted with a check when on.
pub fn filter_chip(ui: &mut Ui, text: &str, on: bool, menu: bool, pal: &crate::theme::Pal) -> Response {
    let fg = if on { pal.nav_on_text } else { pal.text };
    let galley = crate::bidi::no_wrap(ui.painter(), text.to_string(), font(13.0), fg);
    let lead = if on { 22.0 } else { 0.0 };
    let tail = if menu { 18.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 24.0 + lead + tail, 32.0), Sense::click());
    let fill = if on { pal.nav_on } else if resp.hovered() { pal.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
    if !on {
        ui.painter().rect_stroke(r.shrink(0.5), CornerRadius::same(8), egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
    }
    let mut x = r.left() + 12.0;
    if on {
        crate::bidi::text(ui.painter(), egui::pos2(x + 7.0, r.center().y), Align2::CENTER_CENTER, crate::theme::icon::CHECK, icon_font(12.0), fg);
        x += lead;
    }
    ui.painter().galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, fg);
    if menu {
        crate::bidi::text(ui.painter(), egui::pos2(r.right() - 16.0, r.center().y), Align2::CENTER_CENTER, crate::theme::icon::DOWN, icon_font(9.0), fg);
    }
    resp
}

/// A small rounded label chip.
pub fn chip(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, size: f32) -> Response {
    let galley = crate::bidi::no_wrap(ui.painter(), text.to_string(), font(size), fg);
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 10.0, galley.size().y + 2.0), Sense::click());
    ui.painter().rect_filled(r, CornerRadius::same(4), bg);
    ui.painter().galley(egui::pos2(r.left() + 5.0, r.top() + 1.0), galley, fg);
    resp
}

/// Thin line across the available width.
pub fn hline(ui: &mut Ui, color: Color32) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, color);
}

/// Formats a count like Gmail: 1,234
pub fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
