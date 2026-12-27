//! Small drawing helpers shared by the views: round icon buttons, pills, avatars, chips.

use crate::images::Images;
use crate::bidi::Tip;
use crate::theme::{avatar_color, font, icon_font, medium, mix};
use egui::{Align2, Color32, CornerRadius, Rect, Response, Sense, Ui, vec2};

/// A round icon button with a hover circle, like Gmail's toolbar buttons.
pub fn icon_btn(ui: &mut Ui, icon: &str, tip: &str, size: f32, color: Color32) -> Response {
    let d = (size * 2.0).max(28.0);
    let (r, resp) = ui.allocate_exact_size(vec2(d, d), Sense::click());
    let hover = ui.visuals().widgets.hovered.bg_fill;
    if lit(&resp) {
        ui.painter().circle_filled(r.center(), d / 2.0, hover);
    }
    crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, icon, icon_font(size), color);
    if !tip.is_empty() {
        resp.tip(tip)
    } else {
        resp
    }
}

/// Under the mouse, or where the keyboard is.
pub fn lit(r: &Response) -> bool {
    r.hovered() || r.has_focus()
}

/// Whether the mouse went somewhere in this frame. (egui's own `is_moving` needs two places within
/// a tenth of a second, and says no as long as a busy PC draws less often than that.)
pub fn mouse_moves(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.is_moving() || i.pointer.delta() != egui::Vec2::ZERO)
}

/// Whether this row of a menu was chosen. The menu closes then, also when it was with Enter (egui
/// sees to that only for the mouse).
pub fn chosen(ui: &mut Ui, r: &Response) -> bool {
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    if r.clicked() {
        ui.close();
    }
    r.clicked()
}

/// Rows of a menu that are egui's own buttons.
pub trait Rows {
    /// Returns whether it was chosen.
    fn menu_btn<'a>(&mut self, text: impl egui::IntoAtoms<'a>) -> bool;
    /// One with its keys at the right, that may be of no use now.
    fn menu_keys(&mut self, on: bool, text: &str, keys: &str) -> bool;
}

impl Rows for Ui {
    fn menu_btn<'a>(&mut self, text: impl egui::IntoAtoms<'a>) -> bool {
        let r = self.button(text);
        chosen(self, &r)
    }

    fn menu_keys(&mut self, on: bool, text: &str, keys: &str) -> bool {
        let r = self.add_enabled(on, egui::Button::new(text).shortcut_text(keys));
        chosen(self, &r)
    }
}

/// A row of a menu as Gmail draws them: an icon (or the room for one), and the text. Returns
/// whether it was chosen, and the menu is closed then.
pub fn menu_item(ui: &mut Ui, pal: &crate::theme::Pal, icon: &str, text: &str) -> bool {
    let resp = menu_row(ui, pal, icon, text);
    chosen(ui, &resp)
}

/// Such a row whose menu stays open (what it opens takes the menu's place).
pub fn menu_row(ui: &mut Ui, pal: &crate::theme::Pal, icon: &str, text: &str) -> Response {
    const LEFT: f32 = 46.0;
    let g = crate::bidi::truncated(ui.painter(), text, font(14.0), pal.text, 340.0);
    let want = LEFT + g.size().x + 24.0;
    // (a menu that's opened for the first time asks how wide it has to be)
    let w = if ui.is_sizing_pass() { want } else { ui.available_width().max(want) };
    let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    if lit(&resp) {
        ui.painter().rect_filled(r, CornerRadius::same(4), pal.hover);
    }
    ui.painter().text(egui::pos2(r.left() + 22.0, r.center().y), Align2::CENTER_CENTER, icon, icon_font(15.0), pal.dim);
    ui.painter().galley(egui::pos2(r.left() + LEFT, r.center().y - g.size().y / 2.0), g, pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The line between the groups of a menu.
pub fn menu_line(ui: &mut Ui) {
    ui.add(egui::Separator::default().spacing(13.0));
}

/// What a menu made of [`menu_item`]s needs: its rows touch.
pub fn menu_rows(ui: &mut Ui, w: f32) {
    crate::theme::menu_pad(ui);
    ui.set_min_width(w);
    ui.spacing_mut().item_spacing.y = 0.0;
}

/// Text that does something when it's clicked, as Gmail's settings have it: in the links' color,
/// underlined under the mouse, maybe with an icon before it.
pub fn link(ui: &mut Ui, pal: &crate::theme::Pal, icon: Option<&str>, text: &str) -> Response {
    let color = if ui.is_enabled() { pal.link } else { pal.faint };
    let g = crate::bidi::no_wrap(ui.painter(), text, font(14.0), color);
    let lead = if icon.is_some() { 26.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(lead + g.size().x, 28.0), Sense::click());
    if let Some(i) = icon {
        ui.painter().text(egui::pos2(r.left() + 9.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(14.0), color);
    }
    let bottom = r.center().y + g.size().y / 2.0;
    if lit(&resp) {
        ui.painter().hline(r.left() + lead..=r.right(), bottom, egui::Stroke::new(1.0, color));
    }
    ui.painter().galley(egui::pos2(r.left() + lead, bottom - g.size().y), g, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The room between a toolbar's buttons: none where they'd hardly fit (next to the list).
pub fn tool_gap(ui: &Ui) -> f32 {
    if ui.available_width() > 680.0 { 4.0 } else { 0.0 }
}

/// A button of a toolbar, as big as Gmail's; smaller where the buttons stand close together
/// (see [`tool_gap`]).
pub fn tool_btn(ui: &mut Ui, icon: &str, tip: &str, color: Color32) -> Response {
    let d = if ui.spacing().item_spacing.x < 4.0 { 32.0 } else { 40.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(d, d), Sense::click());
    if lit(&resp) {
        ui.painter().circle_filled(r.center(), d / 2.0, ui.visuals().widgets.hovered.bg_fill);
    }
    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, icon_font(15.0), color);
    resp.tip(tip)
}

/// The thin line between the groups of a toolbar.
pub fn tool_sep(ui: &mut Ui, color: Color32) {
    let gap = ui.spacing().item_spacing.x;
    let (r, _) = ui.allocate_exact_size(vec2(if gap < 4.0 { 7.0 } else { 9.0 }, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), egui::Stroke::new(1.0, color));
}

/// A round button with an outline ("Add reaction" next to Reply and Forward).
pub fn round_btn(ui: &mut Ui, icon: &str, d: f32, stroke: Color32, color: Color32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(d, d), Sense::click());
    if lit(&resp) {
        ui.painter().circle_filled(r.center(), d / 2.0, ui.visuals().widgets.hovered.bg_fill);
    }
    ui.painter().circle_stroke(r.center(), d / 2.0 - 0.5, egui::Stroke::new(1.0, stroke));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, icon_font(15.0), color);
    resp
}

/// Gmail's small "•••" (24 by 11): the mail a message answers, folded away. Returns whether it
/// was clicked.
pub fn dots(ui: &Ui, resp: Response, open: bool, under: Color32, text: Color32) -> bool {
    let r = resp.rect;
    ui.painter().rect_filled(r, CornerRadius::same((r.height() / 2.0) as u8), mix(under, text, if lit(&resp) { 0.26 } else { 0.16 }));
    for k in [-1.0f32, 0.0, 1.0] {
        ui.painter().circle_filled(r.center() + vec2(k * 5.0, 0.0), 1.5, mix(under, text, 0.75));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(if open { "Hide expanded content" } else { "Show trimmed content" }).clicked()
}

/// The little triangle of something with a menu.
pub fn triangle(p: &egui::Painter, at: egui::Pos2, c: Color32) {
    p.add(egui::Shape::convex_polygon(vec![at + vec2(-4.0, -2.0), at + vec2(4.0, -2.0), at + vec2(0.0, 2.5)], c, egui::Stroke::NONE));
}

/// ... of something folded: it points to the right.
pub fn triangle_right(p: &egui::Painter, at: egui::Pos2, c: Color32) {
    p.add(egui::Shape::convex_polygon(vec![at + vec2(-2.0, -4.0), at + vec2(2.5, 0.0), at + vec2(-2.0, 4.0)], c, egui::Stroke::NONE));
}

/// Same, at a given spot.
pub fn icon_at(ui: &mut Ui, r: Rect, id: egui::Id, icon: &str, tip: &str, size: f32, color: Color32, hover: Color32) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    if lit(&resp) {
        ui.painter().circle_filled(r.center(), r.width().min(r.height()) / 2.0, hover);
    }
    crate::bidi::text(ui.painter(), r.center(), Align2::CENTER_CENTER, icon, icon_font(size), color);
    if tip.is_empty() { resp } else { resp.tip(tip) }
}

/// A filled rounded button ("Save"). `fill`: from left to right.
pub fn pill(ui: &mut Ui, text: &str, icon: Option<&str>, fill: [Color32; 2], color: Color32) -> Response {
    let galley = crate::bidi::no_wrap(ui.painter(), text.to_string(), medium(14.0), color);
    let iw = if icon.is_some() { 26.0 } else { 0.0 };
    let w = galley.size().x + 40.0 + iw;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let f = if resp.hovered() { fill.map(|c| c.gamma_multiply(0.92)) } else { fill };
    crate::ground::bar(ui.painter(), r, 18, f);
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(18), Color32::from_white_alpha(10));
    }
    ring(ui, &resp, 18);
    let mut x = r.left() + 20.0;
    if let Some(i) = icon {
        crate::bidi::text(ui.painter(), egui::pos2(x + 8.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(15.0), color);
        x += iw;
    }
    ui.painter().galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, color);
    resp
}

/// A line around a button the keyboard is at.
pub fn ring(ui: &Ui, resp: &Response, round: u8) {
    if resp.has_focus() {
        ui.painter().rect_stroke(resp.rect.expand(2.0), CornerRadius::same(round + 2), egui::Stroke::new(2.0, ui.visuals().widgets.noninteractive.fg_stroke.color), egui::StrokeKind::Outside);
    }
}

/// The main button of a dialog; `ok`: whether it can be pressed yet.
pub fn main_btn(ui: &mut Ui, pal: &crate::theme::Pal, ok: bool, text: &str) -> bool {
    let (fill, color) = if ok { (pal.main, pal.main_text) } else { ([pal.line; 2], pal.dim) };
    pill(ui, text, None, fill, color).clicked() && ok
}

/// A checkbox with the list's box icons: egui's own is a dark square that's hard to see on
/// the dark themes.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let mut resp = choice(ui, *on, text, false);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp
}

/// A radio button that can be seen on every theme (see [`check`]).
pub fn radio(ui: &mut Ui, selected: bool, text: &str) -> Response {
    choice(ui, selected, text, true)
}

/// [`radio`] that sets `current` to `value` when picked, like `Ui::radio_value`.
pub fn radio_value<T: PartialEq>(ui: &mut Ui, current: &mut T, value: T, text: &str) -> Response {
    let mut resp = radio(ui, *current == value, text);
    if resp.clicked() && *current != value {
        *current = value;
        resp.mark_changed();
    }
    resp
}

fn choice(ui: &mut Ui, on: bool, text: &str, round: bool) -> Response {
    let v = ui.visuals();
    let (text_c, dim, hover, accent) = (v.widgets.noninteractive.fg_stroke.color, v.widgets.inactive.fg_stroke.color, v.widgets.hovered.bg_fill, v.selection.stroke.color);
    // long ones wrap, like egui's
    let width = (ui.available_width() - 28.0).max(60.0);
    let galley = crate::bidi::galley(ui.painter(), text, font(14.0), text_c, width, 6);
    let row = galley.rows.first().map_or(18.0, |r| r.height());
    let h = (galley.size().y + 26.0 - row).max(26.0);
    let (r, resp) = ui.allocate_exact_size(vec2(28.0 + galley.size().x, h), Sense::click());
    let c = egui::pos2(r.left() + 11.0, r.top() + 13.0);
    if lit(&resp) {
        ui.painter().circle_filled(c, 14.0, hover);
    }
    let edge = if on { if round { accent } else { text_c } } else if resp.hovered() { text_c } else { dim };
    if round {
        ui.painter().circle_stroke(c, 7.5, egui::Stroke::new(1.6, edge));
        if on {
            ui.painter().circle_filled(c, 4.0, accent);
        }
    } else {
        let ic = if on { crate::theme::icon::BOX_CHECKED } else { crate::theme::icon::BOX };
        ui.painter().text(c, Align2::CENTER_CENTER, ic, icon_font(15.0), edge);
    }
    // a Hebrew one is laid out right-aligned: it's drawn from its right end
    let x = crate::bidi::draw_x(&galley, r.left() + 28.0, r.left() + 28.0 + galley.size().x);
    ui.painter().galley(egui::pos2(x, r.top() + (26.0 - row) / 2.0), galley, text_c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An outlined rounded button (Reply / Forward under a conversation).
pub fn outline(ui: &mut Ui, text: &str, icon: Option<&str>, stroke: Color32, color: Color32) -> Response {
    let galley = crate::bidi::no_wrap(ui.painter(), text.to_string(), medium(14.0), color);
    let (lead, need) = if icon.is_some() { (41.0, galley.size().x + 58.0) } else { (24.0, galley.size().x + 48.0) };
    let w = need.max(104.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    if lit(&resp) {
        ui.painter().rect_filled(r, CornerRadius::same(18), ui.visuals().widgets.hovered.bg_fill);
    }
    ui.painter().rect_stroke(r.shrink(0.5), CornerRadius::same(18), egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let x = r.left() + (w - need) / 2.0;
    if let Some(i) = icon {
        crate::bidi::text(ui.painter(), egui::pos2(x + 22.0, r.center().y), Align2::CENTER_CENTER, i, icon_font(15.0), color);
    }
    ui.painter().galley(egui::pos2(x + lead, r.center().y - galley.size().y / 2.0), galley, color);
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
    let fill = if on { pal.nav_on } else if lit(&resp) { pal.hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
    if !on {
        ui.painter().rect_stroke(r.shrink(0.5), CornerRadius::same(8), egui::Stroke::new(1.0, pal.line), egui::StrokeKind::Inside);
    }
    let mut x = r.left() + 12.0;
    if on {
        crate::bidi::text(ui.painter(), egui::pos2(x + 7.0, r.center().y), Align2::CENTER_CENTER, crate::theme::icon::CHECK, icon_font(14.0), fg);
        x += lead;
    }
    ui.painter().galley(egui::pos2(x, r.center().y - galley.size().y / 2.0), galley, fg);
    if menu {
        triangle(ui.painter(), egui::pos2(r.right() - 16.0, r.center().y), fg);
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

/// A label of the open conversation, with a × that takes it off: how wide it'll be.
/// A line of a menu that only says something, level with the text of the rows.
pub fn menu_note(ui: &mut Ui, text: egui::RichText) {
    ui.horizontal(|ui| {
        ui.add_space(ui.spacing().button_padding.x);
        ui.label(text);
    });
}

/// Something to choose from (a drop-down list, a day), as a box like those one writes in.
pub fn boxed<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let was = ui.visuals().widgets.clone();
    crate::theme::framed(ui.visuals_mut());
    let r = add(ui);
    ui.visuals_mut().widgets = was;
    r
}

/// Returns whether its name and its × were clicked.
pub fn label_chip(ui: &mut Ui, name: &str, tip: &str, bg: Color32, fg: Color32) -> (bool, bool) {
    let g = crate::bidi::no_wrap(ui.painter(), name, font(12.0), fg);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 21.0, 18.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(4), bg);
    let (name_r, x_r) = r.split_left_right_at_x(r.right() - 16.0);
    let id = ui.id().with(("label", name));
    let a = ui.interact(name_r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let b = ui.interact(x_r, id.with("x"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if a.has_focus() {
        ui.painter().rect_filled(name_r, CornerRadius::same(4), fg.gamma_multiply(0.2));
    }
    if lit(&b) {
        ui.painter().rect_filled(x_r, CornerRadius::same(4), fg.gamma_multiply(0.2));
    }
    ui.painter().galley(egui::pos2(r.left() + 5.0, r.center().y - g.size().y / 2.0), g, fg);
    crate::bidi::text(ui.painter(), x_r.center(), Align2::CENTER_CENTER, crate::theme::icon::CLOSE, icon_font(9.5), fg);
    (a.clicked(), b.tip(tip).clicked())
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
