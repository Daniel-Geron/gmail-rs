//! To, Cc and Bcc of a message being written: the people in them as chips, what's being typed
//! after them, and who that could be.

use crate::bidi::Tip;
use crate::compose::{Compose, People};
use crate::images::Images;
use crate::mail::Account;
use crate::mime::{parse_addresses, typed_addresses};
use crate::model::Address;
use crate::theme::{Pal, bold, font, hex, icon, icon_font, mix};
use crate::widgets::Rows;
use egui::{Align, Align2, Color32, CornerRadius, Event, Frame, Id, Key, Layout, Margin, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use std::collections::HashMap;

const NAMES: [&str; 4] = ["", "To", "Cc", "Bcc"];
const ROW: f32 = 32.0;
const CHIP: f32 = 24.0;
/// "Every chip" where the index of the selected one goes (Ctrl+A).
const ALL: usize = usize::MAX;

/// To is 1, Cc 2 and Bcc 3.
pub fn list(c: &mut Compose, which: u8) -> &mut People {
    match which {
        1 => &mut c.to,
        2 => &mut c.cc,
        _ => &mut c.bcc,
    }
}

/// The cursor or selection of a text box, as (start, end) in characters.
pub fn selection(ctx: &egui::Context, id: Id) -> Option<(usize, usize)> {
    let r = egui::TextEdit::load_state(ctx, id)?.cursor.char_range()?;
    let [a, b] = r.sorted_cursors();
    Some((a.index.0, b.index.0))
}

pub fn select(ctx: &egui::Context, id: Id, (a, b): (usize, usize)) {
    use egui::text::{CCursor, CCursorRange};
    let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(b), secondary: CCursor::new(a), h_pos: None }));
    st.store(ctx, id);
}

/// Leaves Tab, the arrows and Esc to the box while it has the focus (egui would move the focus).
pub fn hold_keys(ctx: &egui::Context, id: Id) {
    ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
}

/// Automatic senders: hardly anyone means to write to one.
fn robot(email: &str) -> bool {
    ["noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "notification", "mailer-daemon"].iter().any(|r| email.contains(r))
}

/// People to suggest for `typed`, best first: those this account writes to (the more and the
/// later, the higher), then the others in its mail, then the user's other accounts and their
/// people. Nobody who's in `there` already.
pub fn suggest(accts: &[Account], from: &str, typed: &str, there: &[Address]) -> Vec<Address> {
    let q = typed.trim().trim_matches(['"', '<']).to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let now = chrono::Utc::now().timestamp_millis();
    // address -> (class, -score, who)
    let mut best: HashMap<String, (u32, i64, Address)> = HashMap::new();
    let mut add = |a: &Address, far: bool, wrote: Option<&(u32, i64)>| {
        let (n, e) = (a.name.to_lowercase(), a.email.to_lowercase());
        let start = |w: &str| e.starts_with(w) || n.split(|c: char| c.is_whitespace() || "\"'(-.".contains(c)).any(|x| x.starts_with(w)) || e.split(['.', '@', '-', '_', '+']).any(|x| x.starts_with(w));
        let starts = words.iter().all(|w| start(w)) || n.starts_with(&q);
        if !(starts || n.contains(&q) || e.contains(&q)) || there.iter().any(|x| x.is(&a.email)) {
            return;
        }
        let class = u32::from(robot(&e)) * 8 + u32::from(!starts) * 4 + u32::from(far) * 2 + u32::from(wrote.is_none());
        // someone written to twice this month comes before someone written to five times last year
        let score = wrote.map_or(0, |(times, last)| ((*times as f64) * 0.5f64.powf((now - last).max(0) as f64 / 86_400_000.0 / 45.0) * 1e6) as i64);
        match best.get_mut(&e) {
            Some(b) => {
                if (class, -score) < (b.0, b.1) {
                    (b.0, b.1) = (class, -score);
                }
                if b.2.name.is_empty() {
                    b.2.name = a.name.clone();
                }
            }
            None => {
                best.insert(e, (class, -score, a.clone()));
            }
        }
    };
    for a in accts {
        let far = a.info.email != from;
        let wrote = |x: &Address| a.written.get(&x.email.to_lowercase());
        let own = a.info.sender();
        add(&own, true, wrote(&own));
        a.contacts.iter().for_each(|c| add(c, far, wrote(c)));
    }
    let mut v: Vec<(u32, i64, Address)> = best.into_values().collect();
    v.sort_by(|a, b| (a.0, a.1, &a.2.email).cmp(&(b.0, b.1, &b.2.email)));
    v.truncate(8);
    v.into_iter().map(|x| x.2).collect()
}

/// The address with the name it's known by, if it came without one.
fn named(accts: &[Account], from: &str, mut a: Address) -> Address {
    if a.name.is_empty() {
        let mut all: Vec<&Account> = accts.iter().collect();
        all.sort_by_key(|x| x.info.email != from);
        let known = |x: &&Account| x.contacts.iter().find(|c| c.is(&a.email) && !c.name.is_empty()).map(|c| c.name.clone()).or_else(|| a.is(&x.info.email).then(|| x.info.sender().name));
        if let Some(n) = all.iter().find_map(known) {
            a.name = n;
        }
    }
    a
}

/// The suggestions for what's typed in this box now.
fn hits(accts: &[Account], c: &mut Compose, which: u8) -> Vec<Address> {
    let typed = list(c, which).typing.trim().to_string();
    if typed.is_empty() || c.ui.no_list {
        return vec![];
    }
    let there: Vec<Address> = c.to.list.iter().chain(&c.cc.list).chain(&c.bcc.list).cloned().collect();
    let asked = (typed, there.len());
    if c.ui.hits.as_ref().is_none_or(|h| h.0 != asked) {
        let found = suggest(accts, &c.from.email, &asked.0, &there);
        c.ui.hits = Some((asked, found));
    }
    c.ui.hits.as_ref().map(|h| h.1.clone()).unwrap_or_default()
}

/// What's been typed becomes people. With `pick`, whoever is highlighted in the list is meant,
/// unless it's a whole address already.
fn finish(accts: &[Account], c: &mut Compose, which: u8, pick: bool) -> bool {
    let found = if pick { hits(accts, c, which) } else { vec![] };
    let (at, moved) = (c.ui.pick, c.ui.picked);
    let from = c.from.email.clone();
    let p = list(c, which);
    let typed = std::mem::take(&mut p.typing);
    if typed.trim().is_empty() {
        return false;
    }
    let all = typed_addresses(&typed);
    let whole = !all.is_empty() && all.iter().all(Address::valid);
    match found.get(at.min(found.len().saturating_sub(1))).filter(|_| !whole || moved) {
        Some(h) => p.add(h.clone()),
        None => all.into_iter().for_each(|a| p.add(named(accts, &from, a))),
    }
    (c.ui.pick, c.ui.picked, c.ui.no_list, c.ui.chip) = (0, false, false, None);
    true
}

/// Nothing is left half typed: before sending, or when the box is left.
pub fn finish_all(accts: &[Account], c: &mut Compose) {
    for which in 1..=3 {
        finish(accts, c, which, false);
    }
}

/// What happened in a box.
#[derive(Default)]
pub struct Did {
    pub changed: bool,
    /// Tab, and nothing left to finish here: on to the next box (false: back, with Shift)
    pub go: Option<bool>,
    /// "Cc" or "Bcc" was clicked
    pub show: Option<u8>,
    pub focused: bool,
    /// what came after that Tab in the same frame: it's for the next box
    pub later: Vec<Event>,
}

/// A chip being dragged to another box.
struct Dragged(u8, usize);

/// Takes out the selected chips. Returns them.
fn take_chips(c: &mut Compose, which: u8, k: usize) -> Vec<Address> {
    c.ui.chip = None;
    let p = list(c, which);
    if k == ALL {
        std::mem::take(&mut p.list)
    } else if k < p.list.len() {
        vec![p.list.remove(k)]
    } else {
        vec![]
    }
}

/// One event for a box that has the focus. True: it's dealt with (the text box doesn't get it).
fn event(ctx: &egui::Context, accts: &[Account], c: &mut Compose, which: u8, e: &Event, did: &mut Did) -> bool {
    let empty = list(c, which).typing.is_empty();
    let n = list(c, which).list.len();
    let chip = c.ui.chip.filter(|x| x.0 == which).map(|x| x.1);
    match e {
        Event::Key { key, pressed: true, modifiers: m, .. } => match key {
            Key::Tab if !m.ctrl && !m.alt => {
                if m.shift {
                    did.changed |= finish(accts, c, which, false);
                    did.go = Some(false);
                } else {
                    // (someone picked from the list: another one may follow)
                    let picks = !hits(accts, c, which).is_empty();
                    let done = finish(accts, c, which, true);
                    did.changed |= done;
                    did.go = (!done || !picks).then_some(true);
                }
                true
            }
            Key::Enter if !m.ctrl && !m.command => {
                did.changed |= finish(accts, c, which, true);
                true
            }
            Key::ArrowDown | Key::ArrowUp if !m.any() => {
                let len = hits(accts, c, which).len();
                if len > 0 {
                    c.ui.pick = (c.ui.pick.min(len - 1) + if *key == Key::ArrowDown { 1 } else { len - 1 }) % len;
                    c.ui.picked = true;
                }
                len > 0
            }
            Key::ArrowLeft if empty && n > 0 && !m.any() => {
                c.ui.chip = Some((which, match chip {
                    Some(ALL) | Some(0) => 0,
                    Some(k) => k - 1,
                    None => n - 1,
                }));
                true
            }
            Key::ArrowRight if chip.is_some() && !m.any() => {
                c.ui.chip = chip.filter(|k| *k != ALL && k + 1 < n).map(|k| (which, k + 1));
                true
            }
            Key::Backspace | Key::Delete if chip.is_some() => {
                take_chips(c, which, chip.unwrap());
                did.changed = true;
                true
            }
            Key::Backspace if empty && n > 0 => {
                c.ui.chip = Some((which, n - 1));
                true
            }
            Key::A if m.command && empty && n > 0 => {
                c.ui.chip = Some((which, ALL));
                true
            }
            Key::Escape if chip.is_some() => {
                c.ui.chip = None;
                true
            }
            Key::Escape if !hits(accts, c, which).is_empty() => {
                c.ui.no_list = true;
                true
            }
            _ => false,
        },
        Event::Text(t) => match t.as_str() {
            "," | ";" => {
                // "Levi, Dana" <dana@x.com>
                let typed = &list(c, which).typing;
                if typed.trim_start().starts_with('"') && typed.matches('"').count() == 1 {
                    return false;
                }
                did.changed |= finish(accts, c, which, true);
                true
            }
            " " => {
                let typed = list(c, which).typing.trim().to_string();
                let whole = !typed.contains(['<', '"', ' ']) && parse_addresses(&typed).first().is_some_and(Address::valid);
                if whole {
                    did.changed |= finish(accts, c, which, false);
                }
                whole
            }
            _ => {
                c.ui.chip = None;
                false
            }
        },
        Event::Copy | Event::Cut if chip.is_some() => {
            let k = chip.unwrap();
            let all: Vec<String> = list(c, which).list.iter().enumerate().filter(|(i, _)| k == ALL || *i == k).map(|(_, a)| a.typed()).collect();
            ctx.copy_text(all.join(", "));
            if matches!(e, Event::Cut) {
                take_chips(c, which, k);
                did.changed = true;
            }
            true
        }
        Event::Paste(s) => {
            if let Some(k) = chip {
                take_chips(c, which, k);
            }
            let from = c.from.email.clone();
            let p = list(c, which);
            let all = typed_addresses(&format!("{}{s}", p.typing));
            let good = all.iter().filter(|a| a.valid()).count();
            // (a word that's only part of an address goes on being typed)
            if good == 0 || good < all.len() && !s.contains([',', ';', '\n']) {
                return false;
            }
            p.typing.clear();
            all.into_iter().for_each(|a| p.add(named(accts, &from, a)));
            did.changed = true;
            true
        }
        _ => false,
    }
}

/// Goes through this frame's events before the text box sees them.
fn keys(ctx: &egui::Context, accts: &[Account], c: &mut Compose, which: u8, did: &mut Did) {
    let mut events = ctx.input_mut(|i| std::mem::take(&mut i.events)).into_iter();
    let mut rest: Vec<Event> = vec![];
    while let Some(e) = events.next() {
        // letters typed just before Tab, Enter or a comma in the same frame belong to the name
        // it finishes
        let ends = matches!(&e, Event::Key { key: Key::Tab | Key::Enter, pressed: true, .. }) || matches!(&e, Event::Text(t) if matches!(t.as_str(), "," | ";" | " "));
        if ends {
            let p = list(c, which);
            rest.retain(|x| match x {
                Event::Text(t) => {
                    p.typing.push_str(t);
                    did.changed = true;
                    false
                }
                _ => true,
            });
        }
        if !event(ctx, accts, c, which, &e, did) {
            rest.push(match e {
                // one line: what's on several lines are several people
                Event::Paste(s) => Event::Paste(s.trim().replace("\r\n", "\n").replace(['\n', '\t'], ", ")),
                e => e,
            });
        }
        if did.go.is_some() {
            did.later = events.collect();
            break;
        }
    }
    ctx.input_mut(|i| i.events = rest);
}

fn chip_width(ui: &Ui, a: &Address) -> f32 {
    crate::bidi::no_wrap(ui.painter(), a.display(), font(13.0), Color32::WHITE).size().x + 52.0
}

/// The colors of an address that isn't one: (behind it, its text).
fn bad(pal: &Pal) -> (Color32, Color32) {
    if pal.dark { (mix(pal.panel, pal.red, 0.22), pal.red) } else { (hex(0xfce8e6), hex(0xc5221f)) }
}

/// The account's own picture, if this is one of the user's addresses.
pub fn picture(accts: &[Account], a: &Address) -> String {
    accts.iter().find(|x| a.is(&x.info.email)).map(|x| x.info.picture.clone()).unwrap_or_default()
}

fn paint_chip(ui: &Ui, pal: &Pal, images: &mut Images, accts: &[Account], r: Rect, a: &Address, on: bool, hover: bool) {
    let round = CornerRadius::same((CHIP / 2.0) as u8);
    let ok = a.valid();
    let (fill, text) = match () {
        _ if on => (pal.nav_on, pal.nav_on_text),
        _ if !ok => bad(pal),
        _ if hover => (pal.hover, pal.text),
        _ => (Color32::TRANSPARENT, pal.text),
    };
    ui.painter().rect_filled(r, round, fill);
    if !on {
        ui.painter().rect_stroke(r.shrink(0.5), round, Stroke::new(1.0, if ok { mix(pal.panel, pal.faint, 0.55) } else { text }), StrokeKind::Inside);
    }
    let dot = Rect::from_center_size(pos2(r.left() + CHIP / 2.0, r.center().y), vec2(CHIP - 5.0, CHIP - 5.0));
    if ok {
        crate::widgets::avatar(ui, images, dot, &a.name, &a.email, &picture(accts, a));
    } else {
        ui.painter().circle_filled(dot.center(), dot.width() / 2.0, text);
        crate::bidi::text(ui.painter(), dot.center(), Align2::CENTER_CENTER, "!", bold(13.0), fill);
    }
    let g = crate::bidi::truncated(ui.painter(), a.display(), font(13.0), text, r.width() - 51.0);
    ui.painter().galley(pos2(dot.right() + 6.0, r.center().y - g.size().y / 2.0), g, text);
    crate::bidi::text(ui.painter(), pos2(r.right() - 12.0, r.center().y), Align2::CENTER_CENTER, icon::CLOSE, icon_font(11.0), if on || !ok { text } else { pal.dim });
}

/// The start of `text` up to and including the first place `q` is in it, and the rest.
fn matched<'a>(text: &'a str, q: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let q: Vec<char> = q.to_lowercase().chars().collect();
    let c: Vec<(usize, char)> = text.char_indices().collect();
    let same = |a: char, b: char| a.to_lowercase().next() == Some(b);
    let at = (0..c.len()).find(|&i| c.len() - i >= q.len() && q.iter().enumerate().all(|(k, x)| same(c[i + k].1, *x)))?;
    let byte = |i: usize| c.get(i).map_or(text.len(), |x| x.0);
    Some((&text[..byte(at)], &text[byte(at)..byte(at + q.len())], &text[byte(at + q.len())..]))
}

/// A line of a suggestion, with what was typed in bold.
pub fn line(ui: &Ui, text: &str, q: &str, size: f32, color: Color32, strong: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let fmt = |f, c| egui::TextFormat::simple(f, c);
    match matched(text, q) {
        Some((a, m, b)) if !m.is_empty() => {
            job.append(a, 0.0, fmt(font(size), color));
            job.append(m, 0.0, fmt(bold(size), strong));
            job.append(b, 0.0, fmt(font(size), color));
        }
        _ => job.append(text, 0.0, fmt(font(size), color)),
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    crate::bidi::layout(ui.painter(), job)
}

/// The list under a box. Returns who was clicked.
fn show_hits(ui: &Ui, pal: &Pal, images: &mut Images, accts: &[Account], c: &mut Compose, found: &[Address], typed: &str, at: egui::Pos2) -> Option<usize> {
    let pick = c.ui.pick.min(found.len() - 1);
    let (over, hit) = pick_list(ui, pal, images, accts, Id::new(("people_list", c.id)), found, typed, at, Some(pick));
    if let Some(k) = over {
        (c.ui.pick, c.ui.picked) = (k, true);
    }
    hit
}

/// People to pick from, under a box at `at`. Returns the row the mouse went to and the one it
/// clicked.
#[allow(clippy::too_many_arguments)]
pub fn pick_list(ui: &Ui, pal: &Pal, images: &mut Images, accts: &[Account], id: Id, found: &[Address], typed: &str, at: egui::Pos2, pick: Option<usize>) -> (Option<usize>, Option<usize>) {
    let (mut over, mut hit) = (None, None);
    const W: f32 = 400.0;
    egui::Area::new(id).fixed_pos(at).order(egui::Order::Tooltip).constrain(true).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).corner_radius(8.0).inner_margin(Margin::symmetric(0, 6)).show(ui, |ui| {
            ui.set_width(W);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (k, a) in found.iter().enumerate() {
                let (r, row) = ui.allocate_exact_size(vec2(W, 48.0), Sense::click());
                // the mouse highlights too, but only when it moves: the list may open under it
                if row.hovered() && crate::widgets::mouse_moves(ui) {
                    over = Some(k);
                }
                if over.or(pick) == Some(k) {
                    ui.painter().rect_filled(r, 0.0, pal.hover);
                }
                let dot = Rect::from_center_size(pos2(r.left() + 32.0, r.center().y), vec2(32.0, 32.0));
                crate::widgets::avatar(ui, images, dot, &a.name, &a.email, &picture(accts, a));
                let x = r.left() + 60.0;
                let w = r.right() - 12.0 - x;
                if a.name.is_empty() {
                    let g = line(ui, &a.email, typed, 14.0, pal.text, pal.text, w);
                    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, pal.text);
                } else {
                    ui.painter().galley(pos2(x, r.top() + 5.0), line(ui, &a.name, typed, 14.0, pal.text, pal.text, w), pal.text);
                    ui.painter().galley(pos2(x, r.top() + 25.0), line(ui, &a.email, typed, 12.0, pal.dim, pal.text, w), pal.dim);
                }
                if row.clicked() {
                    hit = Some(k);
                }
            }
        });
    });
    (over, hit)
}

/// One of the boxes. `focus`: the cursor goes there now.
pub fn field(ui: &mut Ui, pal: &Pal, accts: &[Account], images: &mut Images, c: &mut Compose, which: u8, focus: bool) -> Did {
    let ctx = ui.ctx().clone();
    let w = which as usize;
    let mut did = Did::default();
    let had = c.ui.boxes[w].is_some_and(|b| ctx.memory(|m| m.has_focus(b)));
    if had {
        keys(&ctx, accts, c, which, &mut did);
    } else if c.ui.chip.is_some_and(|x| x.0 == which) {
        c.ui.chip = None;
    }
    let full = ui.available_width();
    let lead = if which == 3 { 34.0 } else { 28.0 };
    let links: Vec<(u8, f32)> = [(2, 20.0, c.show_cc), (3, 26.0, c.show_bcc)].into_iter().filter(|l| which == 1 && !l.2).map(|l| (l.0, l.1)).collect();
    let tail: f32 = links.iter().map(|l| l.1 + 8.0).sum();
    let end = |row: usize| full - if row == 0 { tail } else { 0.0 };

    // where everything goes
    let people = list(c, which).list.clone();
    let (mut x, mut row) = (lead, 0);
    let mut spots = vec![];
    for a in &people {
        let cw = chip_width(ui, a).min(full - lead - tail);
        if x > lead && x + cw > end(row) {
            (x, row) = (lead, row + 1);
        }
        spots.push((x, row, cw));
        x += cw + 4.0;
    }
    let typing = list(c, which).typing.clone();
    let need = match () {
        _ if had || focus || !typing.is_empty() => (crate::bidi::no_wrap(ui.painter(), &typing, font(14.0), pal.text).size().x + 16.0).max(110.0),
        _ => 24.0,
    };
    if x > lead && x + need > end(row) {
        (x, row) = (lead, row + 1);
    }
    let place = (x, row, (end(row) - x).max(40.0));
    let height = (row + 1) as f32 * ROW;

    // many people: a few rows of them, the last ones in view
    let most = 4.0 * ROW;
    let top = ui.cursor().min;
    let mut edit: Option<usize> = None;
    let mut drop: Option<usize> = None;
    let mut click = false;
    let area = egui::ScrollArea::vertical().id_salt(("people", c.id, which)).max_height(most).min_scrolled_height(most.min(height)).stick_to_bottom(true).auto_shrink([false, true]);
    let r = area
        .show(ui, |ui| {
            ui.set_width(full);
            let (all, _) = ui.allocate_exact_size(vec2(full, height), Sense::hover());
            click = ui.interact(all, Id::new(("people_all", c.id, which)), Sense::click()).on_hover_cursor(egui::CursorIcon::Text).clicked();
            for (k, (a, (x, row, cw))) in people.iter().zip(&spots).enumerate() {
                let r = Rect::from_min_size(pos2(all.left() + x, all.top() + *row as f32 * ROW + (ROW - CHIP) / 2.0), vec2(*cw, CHIP));
                let resp = ui.interact(r, Id::new(("chip", c.id, which, k)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Default);
                let xr = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(20.0, CHIP));
                let close = ui.interact(xr, Id::new(("chip_x", c.id, which, k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let on = c.ui.chip.is_some_and(|s| s.0 == which && (s.1 == k || s.1 == ALL));
                paint_chip(ui, pal, images, accts, r, a, on, resp.hovered() || close.hovered());
                if close.clicked() {
                    drop = Some(k);
                } else if resp.double_clicked() {
                    edit = Some(k);
                } else if resp.clicked() {
                    c.ui.chip = Some((which, k));
                    c.ui.focus = Some(which);
                }
                if resp.drag_started() {
                    egui::DragAndDrop::set_payload(&ctx, Dragged(which, k));
                }
                if resp.dragged() {
                    if let Some(p) = ctx.pointer_latest_pos() {
                        let mut top = ui.new_child(UiBuilder::new().layer_id(egui::LayerId::new(egui::Order::Tooltip, Id::new("chip_drag"))));
                        top.set_clip_rect(ctx.content_rect());
                        let r = Rect::from_min_size(p + vec2(6.0, 4.0), r.size());
                        top.painter().rect_filled(r, CornerRadius::same(12), pal.panel);
                        paint_chip(&top, pal, images, accts, r, a, true, false);
                    }
                }
                resp.context_menu(|ui| {
                    crate::theme::menu_pad(ui);
                    ui.set_min_width(180.0);
                    if ui.menu_btn("Edit") {
                        edit = Some(k);
                    }
                    if ui.menu_btn("Copy") {
                        ui.ctx().copy_text(a.typed());
                    }
                    if ui.menu_btn("Remove") {
                        drop = Some(k);
                    }
                });
                let tip = match a.valid() {
                    true if a.name.is_empty() => a.email.clone(),
                    true => format!("{}\n{}", a.name, a.email),
                    false => "This isn't a whole email address. Double-click to change it.".to_string(),
                };
                if !resp.dragged() {
                    resp.tip(&tip);
                }
            }
            let (x, row, bw) = place;
            let spot = Rect::from_min_size(pos2(all.left() + x, all.top() + row as f32 * ROW), vec2(bw, ROW));
            let mut child = ui.new_child(UiBuilder::new().id_salt(("people_box", c.id, which)).max_rect(spot).layout(Layout::left_to_right(Align::Center)));
            crate::edit::text_edit(&mut child, &mut list(c, which).typing, font(14.0), false, "people", |t| t.frame(Frame::NONE).desired_width(bw).margin(Margin::symmetric(0, 5)).lock_focus(true))
        })
        .inner;
    c.ui.boxes[w] = Some(r.id);
    crate::bidi::text(ui.painter(), pos2(top.x, top.y + ROW / 2.0), Align2::LEFT_CENTER, NAMES[w], font(14.0), pal.faint);
    let mut lx = top.x + full - tail + 8.0;
    for (k, lw) in links {
        let r = Rect::from_min_size(pos2(lx, top.y + 4.0), vec2(lw, ROW - 8.0));
        let name = NAMES[k as usize];
        let resp = ui.interact(r, Id::new(("people_add", c.id, k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let g = crate::bidi::text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, name, font(14.0), if resp.hovered() { pal.text } else { pal.dim });
        if resp.hovered() {
            ui.painter().hline(g.x_range(), g.bottom() - 1.0, Stroke::new(1.0, pal.text));
        }
        if resp.tip(if k == 2 { "Add Cc recipients (Ctrl+Shift+C)" } else { "Add Bcc recipients (Ctrl+Shift+B)" }).clicked() {
            did.show = Some(k);
        }
        lx += lw + 8.0;
    }
    if r.changed() {
        did.changed = true;
        (c.ui.pick, c.ui.picked, c.ui.no_list, c.ui.chip) = (0, false, false, None);
    }

    // who that could be (also in the frame in which a click on the list takes the focus)
    let mut back = focus || click;
    let found = if had || r.has_focus() { hits(accts, c, which) } else { vec![] };
    if !found.is_empty() {
        let typed = list(c, which).typing.trim().to_string();
        if let Some(k) = show_hits(ui, pal, images, accts, c, &found, &typed, r.rect.left_bottom() + vec2(-8.0, 4.0)) {
            let p = list(c, which);
            p.add(found[k].clone());
            p.typing.clear();
            (c.ui.pick, c.ui.picked, c.ui.no_list) = (0, false, false);
            did.changed = true;
            back = true;
        }
    }
    if let Some(k) = edit {
        did.changed |= finish(accts, c, which, false);
        if let Some(a) = take_chips(c, which, k).pop() {
            let text = a.typed();
            let n = text.chars().count();
            list(c, which).typing = text;
            select(&ctx, r.id, (n, n));
            did.changed = true;
            back = true;
        }
    }
    if let Some(k) = drop {
        take_chips(c, which, k);
        did.changed = true;
        back = true;
    }
    if c.ui.focus.take_if(|f| *f == which).is_some() {
        back = true;
    }
    // a chip from another box
    if let Some(d) = egui::DragAndDrop::payload::<Dragged>(&ctx) {
        let here = Rect::from_min_size(top, vec2(full, height.min(most)));
        if d.0 != which && ctx.pointer_latest_pos().is_some_and(|p| here.contains(p)) {
            ui.painter().rect_stroke(here, CornerRadius::same(6), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
            if ctx.input(|i| i.pointer.any_released()) {
                if let Some(a) = take_chips(c, d.0, d.1).pop() {
                    list(c, which).add(a);
                    did.changed = true;
                    back = true;
                }
            }
        }
    }
    if back {
        r.request_focus();
        ctx.request_repaint();
    }
    hold_keys(&ctx, r.id);
    did.focused = ctx.memory(|m| m.has_focus(r.id));
    // left with something half typed: it counts, right or wrong
    if !did.focused && !ctx.input(|i| i.pointer.any_down()) && !list(c, which).typing.trim().is_empty() {
        did.changed |= finish(accts, c, which, false);
        ctx.request_repaint();
    }
    did
}

/// Everyone in one line, for while something else is being written.
pub fn one_line(ui: &mut Ui, pal: &Pal, c: &Compose, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::Text);
    let y = r.center().y;
    let put = |x: f32, text: &str, color: Color32, most: f32| -> f32 {
        let g = crate::bidi::truncated(ui.painter(), text, font(14.0), color, most);
        let gw = g.size().x;
        ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, color);
        x + gw
    };
    let all: Vec<(u8, Address)> = [(1, &c.to), (2, &c.cc), (3, &c.bcc)].into_iter().flat_map(|(k, p)| p.all().into_iter().map(move |a| (k, a))).collect();
    if all.is_empty() {
        put(r.left(), "Recipients", pal.faint, w);
        return resp;
    }
    let mut x = r.left();
    let mut last = 1;
    for (i, (k, a)) in all.iter().enumerate() {
        if i > 0 {
            x = put(x, ", ", pal.text, w);
        }
        if *k != last {
            x = put(x, &format!("{}: ", NAMES[*k as usize]), pal.faint, w);
            last = *k;
        }
        let more = all.len() - i;
        let room = r.right() - x - if more > 1 { 60.0 } else { 0.0 };
        let width = crate::bidi::no_wrap(ui.painter(), a.display(), font(14.0), pal.text).size().x;
        if width > room && i > 0 {
            put(x, &format!("{more} more"), pal.dim, w);
            break;
        }
        x = put(x, &a.display(), if a.valid() { pal.text } else { bad(pal).1 }, room);
    }
    resp
}

/// "From": the account it goes out from, and a menu with the others.
pub fn from_menu(ui: &mut Ui, pal: &Pal, accts: &[Account], images: &mut Images, c: &mut Compose) -> Option<usize> {
    let mut to = None;
    let open = std::mem::take(&mut c.ui.pick_from);
    ui.horizontal(|ui| {
        ui.set_height(ROW);
        ui.spacing_mut().item_spacing.x = 0.0;
        let (lr, _) = ui.allocate_exact_size(vec2(44.0, ROW), Sense::hover());
        crate::bidi::text(ui.painter(), lr.left_center(), Align2::LEFT_CENTER, "From", font(14.0), pal.faint);
        let full = Address { name: c.from.name.clone(), email: c.from.email.clone() };
        let label = if full.name.is_empty() { full.email.clone() } else { format!("{} <{}>", full.name, full.email) };
        let g = crate::bidi::truncated(ui.painter(), &label, font(14.0), pal.text, ui.available_width() - 24.0);
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 22.0, ROW), Sense::click());
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, pal.text);
        crate::widgets::triangle(ui.painter(), pos2(r.right() - 9.0, r.center().y + 1.0), pal.dim);
        if resp.has_focus() {
            ui.painter().rect_stroke(r.shrink2(vec2(-4.0, 4.0)), CornerRadius::same(4), Stroke::new(1.0, pal.text), egui::StrokeKind::Outside);
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if open {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&resp));
        }
        let menu = egui::Popup::menu(&resp).show(|ui| {
            crate::theme::menu_pad(ui);
            ui.set_width(330.0);
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, a) in accts.iter().enumerate() {
                    let on = a.info.email == c.from.email;
                    let (r, row) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                    if open && on {
                        row.request_focus();
                    }
                    if on || crate::widgets::lit(&row) {
                        ui.painter().rect_filled(r, CornerRadius::same(4), if on { pal.nav_on } else { pal.hover });
                    }
                    if row.has_focus() {
                        ui.painter().rect_stroke(r.shrink(1.0), CornerRadius::same(4), Stroke::new(1.0, pal.text), egui::StrokeKind::Inside);
                    }
                    let (text, dim) = if on { (pal.nav_on_text, pal.nav_on_text) } else { (pal.text, pal.dim) };
                    let dot = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(28.0, 28.0));
                    crate::widgets::avatar(ui, images, dot, &a.info.name, &a.info.email, &a.info.picture);
                    let w = r.width() - 60.0;
                    let g = crate::bidi::truncated(ui.painter(), &a.info.sender().name, font(13.0), text, w);
                    ui.painter().galley(pos2(r.left() + 48.0, r.top() + 4.0), g, text);
                    let g = crate::bidi::truncated(ui.painter(), &a.info.email, font(12.0), dim, w);
                    ui.painter().galley(pos2(r.left() + 48.0, r.top() + 22.0), g, dim);
                    if crate::widgets::chosen(ui, &row) {
                        to = Some(i);
                    }
                }
            });
        });
        c.ui.menu |= menu.is_some();
    });
    to
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccountInfo;
    use egui::Modifiers;

    fn who(name: &str, email: &str) -> Address {
        Address { name: name.into(), email: email.into() }
    }

    fn accts() -> Vec<Account> {
        let me = AccountInfo { email: "dana.levi@gmail.com".into(), name: "Dana Levi".into(), ..Default::default() };
        let mut a = Account { info: me, ..Default::default() };
        a.contacts = vec![who("Rona Bar", "rona@x.com"), who("Ron Cohen", "ron.cohen@x.com"), who("", "no-reply@ron.com"), who("Aaron", "aaron@x.com"), who("רון לוי", "levi@y.co.il")];
        let day = 86_400_000;
        let now = chrono::Utc::now().timestamp_millis();
        a.written = [("ron.cohen@x.com".to_string(), (3, now - 5 * day)), ("rona@x.com".to_string(), (9, now - 700 * day))].into();
        let other = AccountInfo { email: "work@ronco.com".into(), name: "Dana at work".into(), ..Default::default() };
        let mut b = Account { info: other, ..Default::default() };
        b.contacts = vec![who("Ron Cohen (home)", "RON.cohen@x.com"), who("Ronit", "ronit@z.com")];
        vec![a, b]
    }

    fn emails(v: &[Address]) -> Vec<&str> {
        v.iter().map(|a| a.email.as_str()).collect()
    }

    #[test]
    fn suggestions() {
        let a = accts();
        let all = suggest(&a, "dana.levi@gmail.com", "ron", &[]);
        // those written to lately, then long ago, then the other account's; Aaron only has it in
        // the middle; nobody means the robot
        assert_eq!(emails(&all), ["ron.cohen@x.com", "rona@x.com", "ronit@z.com", "work@ronco.com", "aaron@x.com", "no-reply@ron.com"]);
        assert_eq!(emails(&suggest(&a, "dana.levi@gmail.com", "ron", &[who("", "Ron.Cohen@x.com")]))[0], "rona@x.com");
        assert_eq!(emails(&suggest(&a, "dana.levi@gmail.com", "coh ro", &[])), ["ron.cohen@x.com"]);
        assert_eq!(emails(&suggest(&a, "dana.levi@gmail.com", "לוי", &[])), ["levi@y.co.il"]);
        assert!(suggest(&a, "x", " ", &[]).is_empty());
    }

    #[test]
    fn what_was_typed_is_found_in_it() {
        assert_eq!(matched("Ron Cohen", "cO"), Some(("Ron ", "Co", "hen")));
        assert_eq!(matched("רון", "ן"), Some(("רו", "ן", "")));
        assert_eq!(matched("a", "ab"), None);
    }

    /// Runs the To box with these events, one frame each.
    fn run(c: &mut Compose, frames: &[Vec<Event>]) -> Vec<Did> {
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let accts = accts();
        let pal = crate::theme::pal(false, "default");
        let mut images = Images::new(&ctx);
        let mut out = vec![];
        let mut t = 0.0;
        let blank = [vec![], vec![]];
        for (k, events) in blank.iter().chain(frames).chain(&blank[..1]).enumerate() {
            t += 0.02;
            let raw = egui::RawInput { time: Some(t), events: events.clone(), focused: true, ..Default::default() };
            ctx.run_ui(raw, |ui| {
                ui.set_width(500.0);
                out.push(field(ui, &pal, &accts, &mut images, c, 1, k == 0));
            })
            .textures_delta
            .clear();
        }
        out.drain(..2);
        out
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn typed(s: &str) -> Vec<Vec<Event>> {
        s.chars().map(|c| vec![Event::Text(c.to_string())]).collect()
    }

    fn new() -> Compose {
        Compose::new(1, &AccountInfo { email: "dana.levi@gmail.com".into(), name: "Dana Levi".into(), ..Default::default() }, "")
    }

    #[test]
    fn typing_people() {
        let (tab, enter) = (key(Key::Tab, Modifiers::NONE), key(Key::Enter, Modifiers::NONE));
        // the first suggestion, with Tab; the next Tab goes on
        let mut c = new();
        let did = run(&mut c, &[typed("ron"), vec![vec![tab.clone()], vec![tab.clone()]]].concat());
        assert_eq!(emails(&c.to.list), ["ron.cohen@x.com"]);
        assert_eq!(did.iter().filter_map(|d| d.go).collect::<Vec<_>>(), [true]);
        // the second one
        let mut c = new();
        run(&mut c, &[typed("ron"), vec![vec![key(Key::ArrowDown, Modifiers::NONE)], vec![enter.clone()]]].concat());
        assert_eq!(emails(&c.to.list), ["rona@x.com"]);
        // a whole address is what it says, whoever is in the list; its name is known, though
        let mut c = new();
        run(&mut c, &[typed("ron.cohen@x.co"), vec![vec![enter.clone()]], typed("levi@y.co.il,")].concat());
        assert_eq!(emails(&c.to.list), ["ron.cohen@x.co", "levi@y.co.il"]);
        assert_eq!(c.to.list[1].name, "רון לוי");
        // a space after an address ends it; one in a name doesn't
        let mut c = new();
        run(&mut c, &[typed("a@b.com "), typed("Dana L")].concat());
        assert_eq!((emails(&c.to.list), c.to.typing.as_str()), (vec!["a@b.com"], "Dana L"));
        // everything in one frame (the window was busy)
        let mut c = new();
        run(&mut c, &[vec![Event::Text("r".into()), Event::Text("on".into()), tab.clone(), tab]]);
        assert_eq!((emails(&c.to.list), c.to.typing.as_str()), (vec!["ron.cohen@x.com"], ""));
    }

    #[test]
    fn chips_by_keyboard() {
        let press = |k| vec![key(k, Modifiers::NONE)];
        let mut c = new();
        c.to = vec![who("A", "a@x.com"), who("B", "b@x.com"), who("C", "c@x.com")].into();
        run(&mut c, &[press(Key::Backspace)]);
        assert_eq!(c.to.list.len(), 3); // selected first
        run(&mut c, &[press(Key::Backspace), press(Key::Backspace)]);
        assert_eq!(emails(&c.to.list), ["a@x.com", "b@x.com"]);
        run(&mut c, &[press(Key::ArrowLeft), press(Key::ArrowLeft), press(Key::Delete)]);
        assert_eq!(emails(&c.to.list), ["b@x.com"]);
        run(&mut c, &[vec![key(Key::A, Modifiers::COMMAND)], press(Key::Backspace)]);
        assert!(c.to.list.is_empty());
    }

    #[test]
    fn pasting_people() {
        let mut c = new();
        run(&mut c, &[vec![Event::Paste("\"Levi, Dana\" <d@x.com>, b@x.com\nc@x.com".into())]]);
        assert_eq!(emails(&c.to.list), ["d@x.com", "b@x.com", "c@x.com"]);
        // part of an address: it goes on being typed
        let mut c = new();
        run(&mut c, &[typed("ro"), vec![vec![Event::Paste("na@x".into())]], typed(".com"), vec![vec![key(Key::Enter, Modifiers::NONE)]]].concat());
        assert_eq!(emails(&c.to.list), ["rona@x.com"]);
        // one that isn't an address among some that are: it's kept, in red
        let mut c = new();
        run(&mut c, &[vec![Event::Paste("b@x.com, nonsense".into())]]);
        assert_eq!(c.to.list.iter().map(Address::valid).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn nothing_typed_gets_lost() {
        let mut c = new();
        let ctx = egui::Context::default();
        crate::theme::setup_fonts(&ctx);
        let (accts, pal) = (accts(), crate::theme::pal(false, "default"));
        let mut images = Images::new(&ctx);
        for k in 0..6 {
            let events = if k == 2 { vec![Event::Text("ronit@z.com".into())] } else { vec![] };
            ctx.run_ui(egui::RawInput { time: Some(k as f64 * 0.02), events, focused: true, ..Default::default() }, |ui| {
                field(ui, &pal, &accts, &mut images, &mut c, 1, k == 0);
                // the user goes on in another box
                let mut s = String::new();
                let r = ui.text_edit_singleline(&mut s);
                if k == 4 {
                    r.request_focus();
                }
            })
            .textures_delta
            .clear();
        }
        assert_eq!((emails(&c.to.list), c.to.typing.as_str()), (vec!["ronit@z.com"], ""));
    }
}
