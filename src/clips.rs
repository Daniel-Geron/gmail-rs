//! The files in the list's rows, as in Gmail: their names under the subject (in the default
//! density; the denser lists have a paper clip), and a calendar page for invitations.
//!
//! A row knows only its messages' headers. Which messages have files is asked in one search for
//! the newest 500 of them; their names cost more, so those are only asked for where they're shown,
//! and once.

use crate::app::{Act, App, now};
use crate::bidi::Tip;
use crate::mail::Ev;
use crate::model::*;
use crate::theme::{Pal, font, hex, icon, icon_font, mix};
use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// A file of a message, as far as a row shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub name: String,
    pub mime: String,
}

impl Clip {
    pub fn is_event(&self) -> bool {
        matches!(self.mime.as_str(), "text/calendar" | "application/ics") || self.name.to_lowercase().ends_with(".ics")
    }
}

/// The files of a message (without the pictures in its text).
pub fn files_of(m: &Message) -> Vec<Clip> {
    m.attachments.iter().filter(|a| !a.inline).map(|a| Clip { name: a.filename.clone(), mime: a.mime.clone() }).collect()
}

/// The icon and color for a kind of file.
pub fn look(name: &str, mime: &str, dark: bool) -> (&'static str, Color32) {
    let ext = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_lowercase());
    let (red, blue, green, yellow, grey) = if dark { (0xf28b82, 0x8ab4f8, 0x81c995, 0xfdd663, 0x9aa0a6) } else { (0xea4335, 0x4285f4, 0x34a853, 0xf9ab00, 0x5f6368) };
    let (ic, color) = match ext.as_str() {
        "pdf" => (icon::FILE_PDF, red),
        "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "gdoc" => (icon::FILE_TEXT, blue),
        "xls" | "xlsx" | "csv" | "ods" | "gsheet" => (icon::FILE_TABLE, green),
        "ppt" | "pptx" | "odp" | "gslides" => (icon::FILE_SLIDES, yellow),
        "zip" | "rar" | "7z" | "tar" | "gz" => (icon::FILE_ZIP, grey),
        "ics" => (icon::EVENT, blue),
        "eml" => (icon::MAIL, grey),
        _ if mime.starts_with("image/") => (icon::FILE_PICTURE, red),
        _ if mime.starts_with("audio/") => (icon::FILE_SOUND, red),
        _ if mime.starts_with("video/") => (icon::FILE_VIDEO, red),
        _ if mime == "text/calendar" => (icon::EVENT, blue),
        _ if mime == "message/rfc822" => (icon::MAIL, grey),
        _ if mime == "application/pdf" => (icon::FILE_PDF, red),
        _ => (icon::FILE, grey),
    };
    (ic, hex(color))
}

/// Gmail's ids are numbers that grow with time.
pub fn older(a: &str, b: &str) -> Ordering {
    (a.len(), a).cmp(&(b.len(), b))
}

/// What Gmail's searches for files found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub files: HashSet<String>,
    pub events: HashSet<String>,
    /// the oldest message they reach back to (empty: the first one there is)
    pub from: String,
}

/// What's known about the files in an account's mail.
#[derive(Default)]
pub struct Clips {
    /// message -> its files
    names: HashMap<String, Vec<Clip>>,
    found: Found,
    /// the newest message those searches know of (empty: they weren't made yet)
    to: String,
    searching: bool,
    asking: bool,
    /// not before this again, after trouble (app time)
    wait: f64,
}

/// What a row shows of its files.
#[derive(Debug, Default)]
pub struct RowClips {
    pub file: bool,
    pub event: bool,
    /// message and file, the newest message's first
    pub clips: Vec<(String, Clip)>,
    /// messages with files whose names aren't known yet
    pub unnamed: Vec<String>,
}

impl Clips {
    pub fn names(&self) -> &HashMap<String, Vec<Clip>> {
        &self.names
    }

    /// Something about files is being asked for.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.searching || self.asking
    }

    pub fn learn(&mut self, msg: &str, files: Vec<Clip>) {
        if self.names.len() > 5000 {
            self.names.clear();
        }
        self.names.insert(msg.to_string(), files);
    }

    fn covers(&self, msg: &str) -> bool {
        !self.to.is_empty() && older(msg, &self.to) != Ordering::Greater && older(&self.found.from, msg) != Ordering::Greater
    }

    /// `now`: unix ms.
    pub fn row(&self, t: &ThreadSummary, now: i64) -> RowClips {
        let mut r = RowClips::default();
        // (a row from a cache that didn't say which message it is)
        let last = t.attachment && !t.messages.iter().any(|m| m.file);
        for (k, m) in t.messages.iter().rev().enumerate() {
            if let Some(v) = self.names.get(&m.id) {
                r.file |= !v.is_empty();
                r.event |= v.iter().any(Clip::is_event);
                for c in v {
                    // (a file that goes back and forth with the answers is there once)
                    if !r.clips.iter().any(|x| x.0 != m.id && x.1 == *c) {
                        r.clips.push((m.id.clone(), c.clone()));
                    }
                }
                continue;
            }
            let event = self.found.events.contains(&m.id);
            let guess = m.file || last && k == 0;
            // (what's in the trash isn't searched, and what came this minute may not be found yet)
            let away = m.labels.iter().any(|l| l == TRASH || l == SPAM);
            let file = event || if self.covers(&m.id) && !away { self.found.files.contains(&m.id) || guess && now - m.date < 600_000 } else { guess };
            r.event |= event;
            r.file |= file;
            if file {
                r.unnamed.push(m.id.clone());
            }
        }
        r
    }
}

impl App {
    /// The files in a row of this account's mail.
    pub fn row_clips(&self, acct: usize, t: &ThreadSummary) -> RowClips {
        self.accts.get(acct).map(|a| a.clips.row(t, chrono::Utc::now().timestamp_millis())).unwrap_or_default()
    }

    /// A message written here has these files.
    pub fn learn_files(&mut self, acct: &str, msg: &str, files: &[crate::mime::Part]) {
        if let Some(i) = self.idx_of(acct) {
            let files = files.iter().filter(|f| f.is_file()).map(|f| Clip { name: f.name.clone(), mime: f.mime.clone() });
            self.accts[i].clips.learn(msg, files.collect());
        }
    }

    /// Asks about the rows on screen: `newest` is their newest message, `unnamed` those whose
    /// files' names are missing.
    pub fn ask_clips(&mut self, acct: usize, newest: &str, unnamed: Vec<String>) {
        let t = now(&self.ctx);
        let Some(a) = self.accts.get_mut(acct) else { return };
        let Some(api) = a.api.clone() else { return };
        let (email, c) = (a.info.email.clone(), &mut a.clips);
        if t < c.wait {
            return;
        }
        if !c.searching && !newest.is_empty() && older(newest, &c.to) == Ordering::Greater {
            c.searching = true;
            let (to, acct, api) = (newest.to_string(), email.clone(), api.clone());
            self.hub.run(move || Ev::ClipsFound { res: api.with_files(), acct, to });
        } else if !c.asking && !c.searching && !unnamed.is_empty() {
            c.asking = true;
            let ids: Vec<String> = unnamed.into_iter().take(12).collect();
            self.hub.run(move || Ev::ClipNames { res: api.file_names(&ids), acct: email });
        }
    }

    pub fn clips_found(&mut self, acct: &str, to: String, res: Result<Found, String>) {
        let t = now(&self.ctx);
        let Some(i) = self.idx_of(acct) else { return };
        let c = &mut self.accts[i].clips;
        c.searching = false;
        match res {
            Ok(f) => (c.found, c.to) = (f, to),
            Err(_) => c.wait = t + 30.0,
        }
    }

    pub fn clip_names(&mut self, acct: &str, res: Result<Vec<(String, Vec<Clip>)>, String>) {
        let t = now(&self.ctx);
        let Some(i) = self.idx_of(acct) else { return };
        let c = &mut self.accts[i].clips;
        c.asking = false;
        match res {
            Ok(v) => v.into_iter().for_each(|(m, files)| c.learn(&m, files)),
            Err(_) => c.wait = t + 30.0,
        }
    }

    /// Opens a file from its chip in the list. The conversation stays as it is, like in Gmail.
    pub fn open_clip(&mut self, thread: &str, msg: &str, name: &str) {
        self.cur = self.owner(thread);
        let Some(a) = self.accts.get_mut(self.cur) else { return };
        let acct = a.info.email.clone();
        let there = a.threads.values().flat_map(|t| t.messages.iter()).find(|m| m.id == msg).and_then(|m| m.attachments.iter().position(|x| !x.inline && x.filename == name));
        if let Some(att) = there {
            self.clip_wanted = None;
            self.acts.push(Act::Preview { msg: msg.to_string(), att });
            return;
        }
        self.clip_wanted = Some((thread.to_string(), msg.to_string(), name.to_string()));
        if self.demo {
            let res = crate::demo::thread(self.cur, thread).ok_or_else(|| "Not found".to_string());
            self.hub.send_now(Ev::Thread { acct, id: thread.to_string(), res });
        } else {
            self.open_thread_quiet(thread);
        }
    }

    /// The conversation of a chip that was clicked is here (or not).
    pub fn clip_came(&mut self, thread: &str, ok: bool) {
        let Some((_, msg, name)) = self.clip_wanted.take_if(|w| w.0 == thread) else { return };
        if ok {
            self.open_clip(thread, &msg, &name);
            // (once is enough: the file isn't in there any more)
            self.clip_wanted = None;
        } else {
            self.toast("The file couldn't be loaded.", None);
        }
    }
}

/// How high the chips make a row, on top of its usual height.
pub const ROOM: f32 = 36.0;
const H: f32 = 28.0;

/// The chips under a row's text, from `left` to `right`. Returns the file that was clicked.
pub fn chips_ui(ui: &mut egui::Ui, pal: &Pal, thread: &str, c: &RowClips, left: f32, right: f32, top: f32, back: Color32) -> Option<(String, String)> {
    let p = ui.painter().clone();
    let mut clicked = None;
    let mut x = left;
    let line = mix(pal.line, pal.faint, if pal.dark { 0.35 } else { 0.25 });
    let total = c.clips.len() + c.unnamed.len();
    let mut shown = 0;
    let chip = |ui: &egui::Ui, x: f32, w: f32, id: Id| {
        let r = Rect::from_min_size(pos2(x, top), vec2(w, H));
        let resp = ui.interact(r, id, Sense::click());
        p.rect(r, CornerRadius::same(H as u8 / 2), if resp.hovered() { mix(back, pal.text, 0.08) } else { Color32::TRANSPARENT }, Stroke::new(1.0, line), egui::StrokeKind::Inside);
        (r, resp)
    };
    let rest = |n: usize| crate::bidi::no_wrap(&p, format!("+{n}"), font(13.0), pal.dim);
    for (k, (msg, clip)) in c.clips.iter().enumerate() {
        let g = crate::bidi::truncated(&p, &clip.name, font(13.0), pal.dim, 150.0);
        let w = g.size().x + 46.0;
        // (room for "+3" after it)
        let left_over = total - k - 1;
        let need = if left_over > 0 { w + 12.0 + rest(left_over).size().x + 24.0 } else { w };
        if x + need > right {
            break;
        }
        let (r, resp) = chip(ui, x, w, Id::new(("clip", thread, k)));
        let (ic, color) = look(&clip.name, &clip.mime, pal.dark);
        crate::bidi::text(&p, pos2(r.left() + 20.0, r.center().y), Align2::CENTER_CENTER, ic, icon_font(13.5), color);
        p.galley(pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, pal.dim);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).tip(&clip.name).clicked() {
            clicked = Some((msg.clone(), clip.name.clone()));
        }
        x += w + 8.0;
        shown += 1;
    }
    // still being asked for
    if c.clips.is_empty() {
        let r = Rect::from_min_size(pos2(x, top), vec2(96.0, H));
        p.rect_stroke(r, CornerRadius::same(H as u8 / 2), Stroke::new(1.0, line), egui::StrokeKind::Inside);
        crate::bidi::text(&p, pos2(r.left() + 20.0, r.center().y), Align2::CENTER_CENTER, icon::ATTACH, icon_font(13.0), pal.faint);
        p.rect_filled(Rect::from_min_size(pos2(r.left() + 34.0, r.center().y - 4.0), vec2(46.0, 8.0)), CornerRadius::same(4), mix(back, pal.text, 0.1));
        return None;
    }
    let hidden = c.clips.len() - shown;
    if hidden > 0 {
        let g = rest(hidden);
        let (r, resp) = chip(ui, x, g.size().x + 24.0, Id::new(("clips", thread)));
        p.galley(r.center() - g.size() / 2.0, g, pal.dim);
        let names: Vec<&str> = c.clips[shown..].iter().map(|x| x.1.name.as_str()).collect();
        resp.tip(&names.join("\n"));
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, file: bool, minutes_ago: i64, labels: &[&str]) -> MsgMeta {
        MsgMeta { id: id.into(), file, date: 10_000_000 - minutes_ago * 60_000, labels: labels.iter().map(|l| l.to_string()).collect(), ..Default::default() }
    }

    fn row(messages: Vec<MsgMeta>) -> ThreadSummary {
        ThreadSummary { attachment: messages.iter().any(|m| m.file), messages, ..Default::default() }
    }

    #[test]
    fn what_a_row_shows() {
        let mut c = Clips::default();
        let see = |c: &Clips, t: &ThreadSummary| {
            let r = c.row(t, 10_000_000);
            (r.file, r.event, r.unnamed.len())
        };
        let (plain, mixed) = (row(vec![msg("m20", false, 60, &[])]), row(vec![msg("m21", true, 60, &[])]));
        // nothing is known: the header says something
        assert_eq!((see(&c, &plain), see(&c, &mixed)), ((false, false, 0), (true, false, 1)));
        // Gmail knows better
        c.found = Found { files: ["m20".to_string()].into(), events: ["m20".to_string()].into(), from: "m9".into() };
        c.to = "m30".into();
        assert_eq!((see(&c, &plain), see(&c, &mixed)), ((true, true, 1), (false, false, 0)));
        // ... except about what's older than that, newer, only just there, or in the trash
        for m in [msg("m8", true, 60, &[]), msg("m31", true, 60, &[]), msg("m22", true, 1, &[]), msg("m23", true, 60, &[TRASH])] {
            assert_eq!(see(&c, &row(vec![m.clone()])), (true, false, 1), "{}", m.id);
        }
        // once their names are known, those count
        let pdf = Clip { name: "a.pdf".into(), mime: "application/pdf".into() };
        c.learn("m20", vec![]);
        c.learn("m21", vec![pdf.clone(), Clip { name: "Invite.ICS".into(), mime: "application/octet-stream".into() }]);
        assert_eq!((see(&c, &plain), see(&c, &mixed)), ((false, false, 0), (true, true, 0)));
        // the newest message's come first, and nothing twice
        c.learn("m25", vec![pdf.clone(), Clip { name: "b.png".into(), mime: "image/png".into() }]);
        let r = c.row(&row(vec![msg("m21", true, 60, &[]), msg("m25", true, 50, &[])]), 10_000_000);
        assert_eq!(r.clips.iter().map(|x| x.1.name.as_str()).collect::<Vec<_>>(), ["a.pdf", "b.png", "Invite.ICS"]);
    }
}
