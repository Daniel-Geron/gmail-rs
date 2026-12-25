//! Invitations, as in Gmail: the event above the messages, what else is in Google Calendar that
//! day, and Yes / No / Maybe. The answer goes through Google Calendar; for an account that
//! didn't allow that (or an event that isn't in it) it's mailed to the organizer, the way every
//! calendar program understands.

use crate::api::Api;
use crate::app::{Act, App};
use crate::auth;
use crate::bidi::Tip;
use crate::compose::{Compose, same_mailbox};
use crate::ics::{self, Answer, Event, Kind, Time};
use crate::mail::Ev;
use crate::model::*;
use crate::theme::{bold, font, hex, icon, icon_font, medium, mix};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, pos2, vec2};
use serde_json::{Value, json};
use std::sync::Arc;

/// What an account's Google Calendar says about an invitation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agenda {
    /// it's in there: its page
    pub page: Option<String>,
    pub mine: Option<Answer>,
    /// the event is this account's own
    pub own: bool,
    /// what else is on that day: when, and its name
    pub others: Vec<(String, String)>,
}

/// An invitation in the open conversation.
#[derive(Clone)]
pub struct Invitation {
    pub event: Arc<Event>,
    /// None: not known (yet)
    pub agenda: Option<Agenda>,
    pub mine: Option<Answer>,
    /// an answer is on its way
    pub busy: bool,
    pub all_guests: bool,
    /// the calendar was asked since the conversation was opened
    pub asked: bool,
    /// ... and couldn't be reached
    pub failed: bool,
}

/// What became of an answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Told {
    /// Google Calendar told the organizer
    Done,
    /// the organizer still has to be told, by mail
    NotYet,
}

fn midnight(d: NaiveDate) -> String {
    let t = Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().unwrap_or_else(Local::now);
    auth::enc(&t.to_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// A time the way Google Calendar has it.
fn read_time(v: &Value) -> Option<Time> {
    match v["dateTime"].as_str() {
        Some(t) => DateTime::parse_from_rfc3339(t).ok().map(|t| Time::At(t.with_timezone(&Local))),
        None => NaiveDate::parse_from_str(v["date"].as_str()?, "%Y-%m-%d").ok().map(Time::Day),
    }
}

fn write_time(t: Time, zone: &str) -> Value {
    match t {
        Time::Day(d) => json!({ "date": d.format("%Y-%m-%d").to_string() }),
        Time::At(t) => json!({ "dateTime": t.to_rfc3339(), "timeZone": if zone.is_empty() { "UTC" } else { zone } }),
    }
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v["items"].as_array().into_iter().flatten().filter(|x| x["status"] != "cancelled")
}

fn mine(ev: &Value) -> Option<Answer> {
    ev["attendees"].as_array()?.iter().find(|a| a["self"] == true).and_then(|a| Answer::read(a["responseStatus"].as_str()?))
}

const EVENTS: &str = "calendars/primary/events";

impl Api {
    /// The event of an invitation in the account's own calendar, where Google usually puts it by
    /// itself.
    fn event(&self, e: &Event) -> Result<Option<Value>, String> {
        if e.uid.is_empty() {
            return Ok(None);
        }
        let v = self.calendar("GET", &format!("{EVENTS}?maxResults=50&iCalUID={}", auth::enc(&e.uid)), None)?;
        let Some(at) = e.occurrence else {
            return Ok(items(&v).find(|x| x["recurringEventId"].is_null()).or_else(|| items(&v).next()).cloned());
        };
        if let Some(x) = items(&v).find(|x| read_time(&x["originalStartTime"]) == Some(at)) {
            return Ok(Some(x.clone()));
        }
        // one day of a series that has no changes of its own yet
        let Some(id) = items(&v).find(|x| x["recurrence"].is_array()).and_then(|x| x["id"].as_str()) else { return Ok(None) };
        let start = match at {
            Time::Day(d) => d.format("%Y-%m-%d").to_string(),
            Time::At(t) => t.to_rfc3339(),
        };
        let v = self.calendar("GET", &format!("{EVENTS}/{}/instances?maxResults=1&originalStart={}", auth::enc(id), auth::enc(&start)), None)?;
        Ok(items(&v).next().cloned())
    }

    /// What the account's calendar says about this event, and what else is on that day.
    pub fn agenda(&self, e: &Event) -> Result<Agenda, String> {
        let ev = self.event(e)?;
        let day = e.start.day();
        let v = self.calendar("GET", &format!("{EVENTS}?singleEvents=true&orderBy=startTime&maxResults=50&timeMin={}&timeMax={}", midnight(day), midnight(day + Duration::days(1))), None)?;
        let others = items(&v).filter(|x| x["iCalUID"] != e.uid.as_str() && mine(x) != Some(Answer::No) && !matches!(x["eventType"].as_str(), Some("workingLocation" | "birthday"))).filter_map(|x| {
            let when = match (read_time(&x["start"])?, read_time(&x["end"])?) {
                (Time::At(a), Time::At(b)) if a != b => format!("{} – {}", a.format("%-I:%M %p"), b.format("%-I:%M %p")),
                (Time::At(a), _) => a.format("%-I:%M %p").to_string(),
                _ => "All day".into(),
            };
            Some((when, x["summary"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("(No title)").to_string()))
        });
        Ok(Agenda {
            page: ev.as_ref().and_then(|x| x["htmlLink"].as_str().map(String::from)),
            mine: ev.as_ref().and_then(mine),
            own: ev.as_ref().is_some_and(|x| x["organizer"]["self"] == true),
            others: others.collect(),
        })
    }

    /// Answers an invitation in the calendar. An event that isn't there yet is put in.
    pub fn answer(&self, e: &Event, me: &Address, a: Answer) -> Result<Told, String> {
        let Some(ev) = self.event(e)? else {
            if a != Answer::No {
                self.add_event(e, Some((me, a)))?;
            }
            return Ok(Told::NotYet);
        };
        let mut who = ev["attendees"].as_array().cloned().unwrap_or_default();
        match who.iter_mut().find(|x| x["self"] == true || x["email"].as_str().is_some_and(|m| same_mailbox(m, &me.email))) {
            Some(x) => x["responseStatus"] = a.google().into(),
            // (invited through a group)
            None => who.push(json!({ "email": me.email, "responseStatus": a.google() })),
        }
        let mut body = json!({ "attendees": who });
        // (the guest list is hidden: only the own answer is changed)
        if ev["attendeesOmitted"] == true {
            body["attendeesOmitted"] = true.into();
        }
        let id = ev["id"].as_str().unwrap_or("");
        self.calendar("PATCH", &format!("{EVENTS}/{}?sendUpdates=all", auth::enc(id)), Some(&body))?;
        Ok(Told::Done)
    }

    /// Puts an event from a mail into the account's calendar.
    pub fn add_event(&self, e: &Event, me: Option<(&Address, Answer)>) -> Result<(), String> {
        let mut who: Vec<Value> = vec![];
        if let Some((me, a)) = me {
            for g in e.guests.iter().filter(|g| !same_mailbox(&g.who.email, &me.email)) {
                let status = Answer::read(&g.answer).map_or("needsAction", Answer::google);
                who.push(json!({ "email": g.who.email, "displayName": g.who.name, "responseStatus": status }));
            }
            who.push(json!({ "email": me.email, "displayName": me.name, "responseStatus": a.google() }));
        }
        let mut body = json!({
            "iCalUID": if e.uid.is_empty() { format!("{:016x}@gmail-rs", crate::mime::random()) } else { e.uid.clone() },
            "summary": e.title,
            "location": e.place,
            "description": e.text,
            "start": write_time(e.start, &e.zone),
            "end": write_time(e.end, &e.zone),
            "sequence": e.sequence,
            "status": "confirmed",
        });
        if !e.repeats.is_empty() && e.occurrence.is_none() {
            body["recurrence"] = json!(e.repeats);
        }
        if let Some(o) = &e.organizer {
            body["organizer"] = json!({ "email": o.email, "displayName": o.name });
        }
        if !who.is_empty() {
            body["attendees"] = json!(who);
        }
        self.calendar("POST", &format!("{EVENTS}/import"), Some(&body)).map(|_| ())
    }
}

/// The account can't be asked about its calendar (as opposed to: right now).
fn no_access(e: &str) -> bool {
    e == auth::CALENDAR_ACCESS || e == auth::CALENDAR_OFF
}

impl App {
    fn person(&self, acct: &str) -> Address {
        self.idx_of(acct).map(|i| self.accts[i].info.sender()).unwrap_or_default()
    }

    /// The invitation in a message, read (and looked up in the calendar) when it's first shown.
    fn invitation(&mut self, m: &Message) -> Option<Invitation> {
        if let Some(i) = self.invites.get_mut(&m.id) {
            let ask = i.as_mut().is_some_and(|i| !std::mem::replace(&mut i.asked, true));
            let i = i.clone();
            if ask {
                self.ask_agenda(&m.id);
            }
            return i;
        }
        let event = m.calendar.as_deref().and_then(ics::parse).filter(|e| e.kind != Kind::Answer);
        let me = self.me();
        let inv = event.map(|e| {
            let said = self.local.answers.iter().find(|a| a.0 == me && a.1 == e.key()).map(|a| a.2);
            let there = e.guests.iter().find(|g| same_mailbox(&g.who.email, &me)).and_then(|g| Answer::read(&g.answer));
            Invitation { event: Arc::new(e), agenda: None, mine: said.or(there), busy: false, all_guests: false, asked: true, failed: false }
        });
        if self.invites.len() > 200 {
            self.invites.clear();
        }
        self.invites.insert(m.id.clone(), inv.clone());
        if inv.is_some() {
            self.ask_agenda(&m.id);
        }
        inv
    }

    /// A conversation is opened: its invitations may have been answered on the phone meanwhile.
    pub fn ask_again(&mut self, thread: &str) {
        let ids: Vec<String> = self.acct().and_then(|a| a.threads.get(thread)).iter().flat_map(|t| &t.messages).map(|m| m.id.clone()).collect();
        for (_, i) in self.invites.iter_mut().filter(|i| ids.contains(i.0)) {
            i.iter_mut().for_each(|i| (i.asked, i.failed) = (false, false));
        }
    }

    /// Looks an invitation up in the account's calendar.
    pub fn ask_agenda(&mut self, msg: &str) {
        let me = self.me();
        let Some(Some(inv)) = self.invites.get(msg) else { return };
        let (event, id) = (inv.event.clone(), msg.to_string());
        if self.demo {
            let agenda = crate::demo::agenda(self.cur, inv.mine);
            self.hub.send_now(Ev::Agenda { acct: me, msg: id, res: agenda.ok_or_else(|| auth::CALENDAR_ACCESS.to_string()) });
            return;
        }
        if self.no_calendar.contains(&me) {
            return;
        }
        if let Some(api) = self.acct().and_then(|a| a.api.clone()) {
            self.hub.run(move || Ev::Agenda { res: api.agenda(&event), acct: me, msg: id });
        }
    }

    pub fn agenda_came(&mut self, acct: &str, msg: &str, res: Result<Agenda, String>) {
        match res {
            Ok(a) => {
                if let Some(Some(inv)) = self.invites.get_mut(msg) {
                    if !inv.busy {
                        inv.mine = a.mine.or(inv.mine);
                    }
                    (inv.agenda, inv.failed) = (Some(a), false);
                }
            }
            Err(e) if no_access(&e) => {
                self.no_calendar.insert(acct.to_string());
            }
            Err(_) => {
                if let Some(Some(inv)) = self.invites.get_mut(msg) {
                    inv.failed = true;
                }
            }
        }
    }

    /// Yes, No or Maybe.
    pub fn answer_invite(&mut self, msg: &str, a: Answer) {
        let acct = self.me();
        let Some(Some(inv)) = self.invites.get_mut(msg) else { return };
        if inv.busy || inv.mine == Some(a) {
            return;
        }
        let before = inv.mine.replace(a);
        let event = inv.event.clone();
        inv.busy = true;
        if self.demo {
            self.hub.send_now(Ev::Answered { acct, msg: msg.to_string(), answer: a, before, res: Ok(Told::Done) });
        } else if self.no_calendar.contains(&acct) {
            self.mail_answer(&acct, msg, a);
        } else if let Some(api) = self.acct().and_then(|a| a.api.clone()) {
            let (me, msg) = (self.person(&acct), msg.to_string());
            self.hub.must(move || Ev::Answered { res: api.answer(&event, &me, a), acct, msg, answer: a, before });
        } else {
            self.hub.send_now(Ev::Answered { acct, msg: msg.to_string(), answer: a, before, res: Err(auth::REAUTH.into()) });
        }
    }

    pub fn answer_came(&mut self, acct: String, msg: String, a: Answer, before: Option<Answer>, res: Result<Told, String>) {
        match res {
            Ok(Told::Done) => {
                self.remember_answer(&acct, &msg, Some(a));
                self.toast(format!("Your answer was sent: {}", a.name()), None);
                if self.me() == acct {
                    self.ask_agenda(&msg);
                }
            }
            Ok(Told::NotYet) => self.mail_answer(&acct, &msg, a),
            Err(e) if no_access(&e) => {
                self.no_calendar.insert(acct.clone());
                self.mail_answer(&acct, &msg, a);
            }
            Err(e) => {
                if let Some(Some(inv)) = self.invites.get_mut(&msg) {
                    (inv.mine, inv.busy) = (before, false);
                }
                let id = self.toast(format!("Your answer wasn't sent. {}", crate::sending::plain(&e)), None);
                if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
                    t.act = Some(("Try again".into(), Act::Answer { msg, answer: a }));
                    t.until += 6.0;
                }
            }
        }
    }

    /// `None`: it was taken back, or couldn't be sent.
    pub fn remember_answer(&mut self, acct: &str, msg: &str, a: Option<Answer>) {
        let Some(Some(inv)) = self.invites.get_mut(msg) else { return };
        inv.busy = false;
        if a.is_none() {
            inv.mine = None;
        }
        let key = inv.event.key();
        let acct = acct.to_string();
        self.local_change(|l| {
            l.answers.retain(|x| !(x.0 == acct && x.1 == key));
            if let Some(a) = a {
                l.answers.push((acct, key, a));
                let n = l.answers.len().saturating_sub(500);
                l.answers.drain(..n);
            }
        });
    }

    /// Tells the organizer by mail.
    fn mail_answer(&mut self, acct: &str, msg: &str, a: Answer) {
        let me = self.person(acct);
        let Some(Some(inv)) = self.invites.get(msg) else { return };
        let e = inv.event.clone();
        let Some(to) = e.organizer.clone() else { return };
        let info = crate::config::AccountInfo { name: me.name.clone(), email: me.email.clone(), ..Default::default() };
        let mut c = Compose::new(self.next_id, &info, "");
        self.next_id += 1;
        c.to.list.push(to);
        let (word, did) = match a {
            Answer::Yes => ("Accepted", "has accepted this invitation"),
            Answer::No => ("Declined", "has declined this invitation"),
            Answer::Maybe => ("Tentative", "might come"),
        };
        let title = if e.title.is_empty() { "(No title)" } else { &e.title };
        c.subject = format!("{word}: {title}");
        c.body = format!("{} {did}.\n\n{title}\n{}", if me.name.is_empty() { &me.email } else { &me.name }, e.when(NaiveDate::MIN));
        c.calendar = Some(e.reply(&me, a));
        c.answers = msg.to_string();
        self.remember_answer(acct, msg, Some(a));
        self.send(c);
    }

    pub fn add_event(&mut self, msg: &str) {
        let acct = self.me();
        let Some(Some(inv)) = self.invites.get_mut(msg) else { return };
        if inv.busy {
            return;
        }
        inv.busy = true;
        let (event, id) = (inv.event.clone(), msg.to_string());
        if let (Some(api), false) = (self.acct().and_then(|a| a.api.clone()), self.demo) {
            self.hub.must(move || Ev::EventAdded { res: api.add_event(&event, None), acct, msg: id });
        } else {
            self.hub.send_now(Ev::EventAdded { acct, msg: id, res: if self.demo { Ok(()) } else { Err(auth::REAUTH.into()) } });
        }
    }

    pub fn event_added(&mut self, acct: &str, msg: &str, res: Result<(), String>) {
        if let Some(Some(inv)) = self.invites.get_mut(msg) {
            inv.busy = false;
            if res.is_ok() {
                inv.agenda.get_or_insert_default().page.get_or_insert_default();
            }
        }
        match res {
            Ok(()) => {
                self.toast("Added to your Google Calendar.", None);
                if self.me() == acct {
                    self.ask_agenda(msg);
                }
            }
            Err(e) if no_access(&e) => {
                self.no_calendar.insert(acct.to_string());
                self.popup = Some(crate::app::Popup::Confirm { title: "", text: format!("{}\n\nAccount: {acct}", auth::CALENDAR_ACCESS), ok: "Sign in again".into(), act: Act::SignInAs(acct.to_string()) });
            }
            Err(e) => {
                self.toast(format!("The event wasn't added. {}", crate::sending::plain(&e)), None);
            }
        }
    }

    /// The event above the messages, from the newest one that has any.
    pub fn invite_ui(&mut self, ui: &mut egui::Ui, thread: &Thread) {
        let Some(m) = thread.messages.iter().rev().find(|m| m.calendar.is_some() && !m.has(DRAFT) && !m.id.starts_with("out:")) else { return };
        let Some(inv) = self.invitation(m) else { return };
        let (pal, e, me) = (self.pal, inv.event.clone(), self.me());
        let p = ui.painter().clone();
        let (left, right) = (ui.cursor().left() + crate::reader::LEFT, ui.max_rect().right() - 16.0);
        let top = ui.cursor().top();
        let w = (right - left).max(240.0);
        let wide = w > 560.0;
        let half = if wide { (w / 2.0).floor() } else { 0.0 };
        let text_w = if wide { half - 71.0 } else { w - 71.0 };
        // --- what's in it, and how high it is
        let when = crate::bidi::galley(&p, &e.when(Local::now().date_naive()), bold(14.0), pal.text, w - 34.0, 2);
        let title = crate::bidi::galley(&p, if e.title.is_empty() { "(No title)" } else { &e.title }, font(22.0), pal.text, w - 34.0, 3);
        let place = (!e.place.is_empty()).then(|| crate::bidi::galley(&p, &e.place, font(14.0), pal.dim, text_w, 4));
        let mut who: Vec<(String, bool)> = vec![];
        if let Some(o) = &e.organizer {
            who.push((o.display(), true));
        }
        let guests = e.guests.iter().filter(|g| e.organizer.as_ref().is_none_or(|o| !o.is(&g.who.email)));
        who.extend(guests.map(|g| (if same_mailbox(&g.who.email, &me) { "You".to_string() } else { g.who.display() }, false)));
        // (alone with the organizer, you know that you're invited)
        who.retain(|g| g.0 != "You" || e.guests.len() > 2);
        let more = if inv.all_guests || who.len() <= 5 { 0 } else { who.len() - 4 };
        who.truncate(if more > 0 { 4 } else { usize::MAX });
        let line = 20.0;
        let place_h = place.as_ref().map_or(0.0, |g| g.size().y.max(line));
        let who_h = (who.len() + (more > 0) as usize) as f32 * line;
        let details = if wide { place_h.max(who_h) } else { place_h + who_h + if place_h > 0.0 && who_h > 0.0 { 8.0 } else { 0.0 } };
        let answers = e.kind == Kind::Invitation && !inv.agenda.as_ref().is_some_and(|a| a.own) && !e.organizer.as_ref().is_some_and(|o| same_mailbox(&o.email, &me));
        // (a time, what's then, whether it's a link)
        let mut day: Vec<(String, String, bool)> = vec![];
        let blocked = self.no_calendar.contains(&me);
        if e.kind != Kind::Cancelled {
            match &inv.agenda {
                Some(a) if a.others.is_empty() => day.push((String::new(), "No other events on this day".into(), false)),
                Some(a) => {
                    let show = if a.others.len() > 4 { 3 } else { 4 };
                    day.extend(a.others.iter().take(show).map(|o| (o.0.clone(), o.1.clone(), false)));
                    if a.others.len() > show {
                        day.push((String::new(), format!("and {} more", a.others.len() - show), false));
                    }
                }
                None if blocked => day.push((String::new(), "Sign in again to see your day here".into(), true)),
                None if inv.failed => day.push((String::new(), "Couldn't load your day. Try again".into(), true)),
                None => day.push((String::new(), "Loading…".into(), false)),
            }
        }
        let (title_at, heads) = (45.0 + when.size().y - line.min(when.size().y), title.size().y.max(28.0));
        let details_at = title_at + heads + 14.0;
        let mut y = details_at + details;
        let day_at = y + if details > 0.0 { 20.0 } else { 0.0 };
        if !day.is_empty() {
            y = day_at + line * (1 + day.len()) as f32;
        }
        let buttons_at = y + 22.0;
        // the buttons, in rows
        let mut btns: Vec<(String, u8, Option<Act>)> = vec![];
        let on = |a: Answer| inv.mine == Some(a);
        if answers {
            for a in Answer::ALL {
                // all alike until one is picked
                let look = if inv.mine.is_none() || on(a) { 0 } else { 1 };
                btns.push((if on(a) { format!("{}  {}", icon::CHECK, a.name()) } else { a.name().to_string() }, look, Some(Act::Answer { msg: m.id.clone(), answer: a })));
            }
        } else if e.kind == Kind::Event {
            match inv.agenda.as_ref().map(|a| a.page.is_some()) {
                Some(true) => btns.push((format!("{}  In your calendar", icon::CHECK), 1, None)),
                _ => btns.push(("Add to calendar".into(), 0, Some(Act::AddEvent(m.id.clone())))),
            }
        }
        if e.kind != Kind::Cancelled {
            if let Some(l) = &e.link {
                btns.push(("Join".into(), 1, Some(Act::Link(l.clone()))));
            }
            // (the name of a meeting app isn't a place)
            let online = e.link.is_some() && ["teams", "zoom", "google meet", "webex", "online"].iter().any(|n| e.place.to_lowercase().contains(n));
            if !e.place.is_empty() && !ics::is_link(&e.place) && !online {
                btns.push(("Directions".into(), 1, Some(Act::Link(format!("https://www.google.com/maps/dir/?api=1&destination={}", auth::enc(&e.place.replace('\n', ", ")))))));
            }
        }
        btns.push((String::new(), 1, None));
        let mut spots: Vec<Rect> = vec![];
        let (mut x, mut by) = (25.0, buttons_at);
        for (t, ..) in &btns {
            let bw = if t.is_empty() { 48.0 } else { crate::bidi::no_wrap(&p, t, medium(14.0), pal.text).size().x + 48.0 };
            if x > 25.0 && x + bw > w - 17.0 {
                (x, by) = (25.0, by + 48.0);
            }
            spots.push(Rect::from_min_size(pos2(left + x, top + by), vec2(bw, 40.0)));
            x += bw + 8.0;
        }
        let cancelled = e.kind == Kind::Cancelled;
        let bottom = if cancelled { y + 17.0 + 36.0 } else { by + 57.0 };
        let r = Rect::from_min_size(pos2(left, top), vec2(w, bottom));
        ui.allocate_rect(Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), bottom)), Sense::hover());
        // --- drawn
        let gmail = pal.compose == hex(0xc2e7ff);
        let back = if pal.dark { mix(pal.panel, pal.text, 0.07) } else if gmail { hex(0xf0f4f9) } else { pal.row_read };
        p.rect_filled(r, CornerRadius::same(12), back);
        let put = |g: Arc<egui::Galley>, x: f32, y: f32, c: Color32| {
            let gx = crate::bidi::draw_x(&g, left + x, left + x + g.size().x);
            p.galley(pos2(gx, top + y), g, c);
        };
        let gap = |g: &egui::Galley, h: f32| (h - g.size().y) / 2.0;
        let one = when.rows.len() < 2;
        put(when.clone(), 17.0, 21.0 + if one { gap(&when, line) } else { 0.0 }, pal.text);
        let single = title.rows.len() < 2;
        put(title.clone(), 17.0, title_at + if single { gap(&title, 28.0) } else { 0.0 }, pal.text);
        let small = |x: f32, y: f32, ic: &str| {
            crate::bidi::text(&p, pos2(left + x, top + y), Align2::CENTER_CENTER, ic, icon_font(15.0), pal.dim);
        };
        if let Some(g) = place {
            small(26.0, details_at + place_h / 2.0, icon::PLACE);
            let pr = Rect::from_min_size(pos2(left + 55.0, top + details_at + gap(&g, place_h)), g.size());
            let to = ics::is_link(&e.place).then(|| e.place.clone());
            if let Some(l) = to {
                let resp = ui.interact(pr, Id::new(("place", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    for row in &g.rows {
                        let rr = row.rect().translate(pr.min.to_vec2());
                        p.hline(rr.x_range(), rr.bottom() - 2.0, Stroke::new(1.0, pal.dim));
                    }
                }
                if resp.clicked() {
                    self.acts.push(Act::Link(l));
                }
            }
            put(g.clone(), 55.0, details_at + gap(&g, place_h), pal.dim);
        }
        if !who.is_empty() {
            let (wx, wy) = if wide && place_h > 0.0 { (half, details_at) } else { (0.0, details_at + if place_h > 0.0 { place_h + 8.0 } else { 0.0 }) };
            small(wx + 26.0, wy + who_h.min(40.0) / 2.0, icon::PEOPLE);
            for (i, (name, boss)) in who.iter().enumerate() {
                let y = wy + i as f32 * line;
                let tail = boss.then(|| crate::bidi::no_wrap(&p, " - Organizer", font(14.0), pal.faint));
                let room = (w - wx) - 69.0 - tail.as_ref().map_or(0.0, |t| t.size().x);
                let g = crate::bidi::truncated(&p, name, font(14.0), pal.dim, room);
                let gw = g.size().x;
                put(g.clone(), wx + 52.0, y + gap(&g, line), pal.dim);
                if let Some(t) = tail {
                    put(t.clone(), wx + 52.0 + gw, y + gap(&t, line), pal.faint);
                }
            }
            if more > 0 {
                let g = crate::bidi::no_wrap(&p, format!("and {more} more"), font(14.0), pal.link);
                let gr = Rect::from_min_size(pos2(left + wx + 52.0, top + wy + who.len() as f32 * line + gap(&g, line)), g.size());
                if ui.interact(gr, Id::new(("guests", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    if let Some(Some(i)) = self.invites.get_mut(&m.id) {
                        i.all_guests = true;
                    }
                }
                p.galley(gr.min, g, pal.link);
            }
        }
        if !day.is_empty() {
            // a little calendar page with that day on it
            let c = Rect::from_center_size(pos2(left + 26.0, top + day_at + line), vec2(17.0, 17.0));
            p.rect_filled(c, CornerRadius::same(3), hex(0x4285f4));
            crate::bidi::text(&p, c.center(), Align2::CENTER_CENTER, e.start.day().format("%-d").to_string(), bold(10.0), Color32::WHITE);
            let g = crate::bidi::no_wrap(&p, "On your Google Calendar", bold(12.0), pal.dim);
            put(g.clone(), 53.0, day_at + gap(&g, line), pal.dim);
            let times = day.iter().map(|d| crate::bidi::no_wrap(&p, &d.0, font(14.0), pal.dim).size().x).fold(0.0, f32::max);
            for (i, (time, text, link)) in day.iter().enumerate() {
                let c = if *link { pal.link } else { pal.text };
                let y = day_at + line * (i + 1) as f32;
                let mut x = 53.0;
                if !time.is_empty() {
                    let g = crate::bidi::no_wrap(&p, time, font(14.0), pal.dim);
                    put(g.clone(), x, y + gap(&g, line), pal.dim);
                    x += times + 12.0;
                }
                let g = crate::bidi::truncated(&p, text, font(14.0), c, w - 17.0 - x);
                let gr = Rect::from_min_size(pos2(left + x, top + y + gap(&g, line)), g.size());
                if *link {
                    let resp = ui.interact(gr, Id::new(("calendar", &m.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if !blocked {
                        if resp.clicked() {
                            self.acts.push(Act::AskAgenda(m.id.clone()));
                        }
                    } else if resp.tip("gmail-rs needs one more permission for this account: its Google Calendar").clicked() {
                        self.acts.push(Act::SignInAs(me.clone()));
                    }
                }
                put(g.clone(), x, y + gap(&g, line), c);
            }
        }
        if cancelled {
            crate::bidi::text(&p, pos2(left + 17.0, top + y + 26.0), Align2::LEFT_CENTER, "This event was cancelled", medium(14.0), pal.red);
        }
        let first = if gmail { (hex(0x00639b), Color32::WHITE) } else { (pal.accent, pal.accent_text) };
        let second = if pal.dark { (mix(back, pal.text, 0.12), pal.text) } else { (pal.compose, pal.compose_text) };
        for ((text, look, act), br) in btns.into_iter().zip(spots) {
            if cancelled {
                break;
            }
            let id = Id::new(("event", &m.id, &text));
            let live = act.is_some() || text.is_empty();
            let resp = ui.interact(br, id, if live { Sense::click() } else { Sense::hover() });
            let (fill, ink) = if look == 0 { first } else { second };
            let fill = if live && resp.hovered() { mix(fill, ink, 0.1) } else { fill };
            p.rect_filled(br, CornerRadius::same(20), if inv.busy && look == 0 { fill.gamma_multiply(0.7) } else { fill });
            if text.is_empty() {
                crate::bidi::text(&p, br.center(), Align2::CENTER_CENTER, icon::MORE_V, icon_font(15.0), ink);
                self.event_menu(&resp.tip("More options"), m, &inv);
                continue;
            }
            let g = crate::bidi::no_wrap(&p, &text, medium(14.0), ink);
            p.galley(br.center() - g.size() / 2.0, g, ink);
            if let (true, Some(a)) = (live && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked(), act) {
                self.acts.push(a);
            }
        }
        // --- under it
        crate::bidi::text(ui.painter(), pos2(left, top + bottom + 24.0), Align2::LEFT_CENTER, "Based on this email", font(12.0), pal.dim);
        ui.add_space(52.0);
    }

    fn event_menu(&mut self, resp: &egui::Response, m: &Message, inv: &Invitation) {
        let e = inv.event.clone();
        let (me, pal) = (self.me(), self.pal);
        egui::Popup::menu(resp).show(|ui| {
            crate::widgets::menu_rows(ui, 240.0);
            let row = |ui: &mut egui::Ui, ic: &str, text: &str| crate::widgets::menu_item(ui, &pal, ic, text);
            let page = inv.agenda.as_ref().and_then(|a| a.page.clone()).filter(|p| !p.is_empty());
            if row(ui, icon::EVENT, "Open in Google Calendar") {
                let url = page.unwrap_or_else(|| format!("https://calendar.google.com/calendar/r/day/{}", e.start.day().format("%Y/%-m/%-d")));
                let sep = if url.contains('?') { '&' } else { '?' };
                self.acts.push(Act::Link(format!("{url}{sep}authuser={}", auth::enc(&me))));
            }
            if e.kind == Kind::Invitation && row(ui, icon::REPLY, "Write to the organizer") {
                self.acts.push(Act::Reply(m.id.clone(), crate::compose::Kind::Reply));
            }
            if let Some(l) = &e.link {
                if row(ui, icon::LINK, "Copy the meeting's link") {
                    ui.ctx().copy_text(l.clone());
                    self.acts.push(Act::Toast("Link copied.".into()));
                }
            }
            if let Some(i) = m.attachments.iter().position(Attachment::is_calendar) {
                if row(ui, icon::DOWNLOAD, "Download the event (.ics)") {
                    self.acts.push(Act::Download { msg: m.id.clone(), att: i, open: false });
                }
            }
        });
    }
}
