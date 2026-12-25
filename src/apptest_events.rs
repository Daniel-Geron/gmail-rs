//! More of the whole app against the stand-in (see apptest.rs): files in the list, and
//! invitations.

use crate::apptest::{Desk, desk, mails};
use crate::fake::{State, Trouble};
use crate::ics::Answer;
use crate::theme::icon;
use chrono::{DateTime, Duration, Local, Timelike};

/// A small picture.
fn png() -> Vec<u8> {
    let mut b = std::io::Cursor::new(vec![]);
    image::RgbImage::from_fn(60, 40, |x, y| image::Rgb([(x * 4) as u8, (y * 6) as u8, 120])).write_to(&mut b, image::ImageFormat::Png).unwrap();
    b.into_inner()
}

/// Tomorrow at this hour.
fn tomorrow(hour: u32) -> DateTime<Local> {
    (Local::now() + Duration::days(1)).with_hour(hour).unwrap().with_minute(0).unwrap().with_second(0).unwrap().with_nanosecond(0).unwrap()
}

/// An invitation from Ron for Dana (and Noa), as Google Calendar writes it.
fn invitation(s: &State, method: &str, uid: &str, title: &str, start: DateTime<Local>, more: &str) -> String {
    let at = |t: DateTime<Local>| t.to_utc().format("%Y%m%dT%H%M%SZ").to_string();
    let me = &s.me;
    let status = if method == "CANCEL" { "CANCELLED" } else { "CONFIRMED" };
    [
        "BEGIN:VCALENDAR", "PRODID:-//Google Inc//Google Calendar 70.9054//EN", "VERSION:2.0", "CALSCALE:GREGORIAN", &format!("METHOD:{method}"), "BEGIN:VEVENT",
        &format!("DTSTART:{}", at(start)), &format!("DTEND:{}", at(start + Duration::minutes(45))), &format!("DTSTAMP:{}", at(Local::now())),
        "ORGANIZER;CN=Ron Cohen:mailto:ron@x.com", &format!("UID:{uid}"),
        &format!("ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=\r\n TRUE;CN={me};X-NUM-GUESTS=0:mailto:{me}"),
        "ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=Noa Levi:mailto:noa@x.com",
        "SEQUENCE:0", &format!("STATUS:{status}"), &format!("SUMMARY:{title}"), "END:VEVENT", "END:VCALENDAR",
    ]
    .iter()
    .filter(|l| !l.is_empty())
    .flat_map(|l| if l.starts_with("SEQUENCE") && !more.is_empty() { vec![l.to_string(), more.to_string()] } else { vec![l.to_string()] })
    .collect::<Vec<_>>()
    .join("\r\n")
        + "\r\n"
}

/// A mail with an invitation to "title".
fn invite(s: &mut State, title: &str, minutes_ago: i64) -> String {
    let uid = format!("{}@google.com", title.to_lowercase().replace(' ', ""));
    let text = invitation(s, "REQUEST", &uid, title, tomorrow(15), "");
    s.mail_with("Ron Cohen <ron@x.com>", &format!("Invitation: {title}"), &[("text/calendar", "", text.as_bytes())], &["INBOX", "UNREAD"], minutes_ago);
    uid
}

#[test]
fn files_in_the_list() {
    let mut d = desk(
        "files",
        |s| {
            mails(s, 6);
            s.mail_with("Ann <ann@x.com>", "Report", &[("application/pdf", "report.pdf", b"%PDF-1.4"), ("image/png", "chart.png", &png())], &["INBOX", "UNREAD"], 10);
            // (looks like one with files, but there aren't any)
            s.mail_with("List <list@x.com>", "Digest", &[], &["INBOX"], 11);
            s.mail_with("Ann <ann@x.com>", "Many", &(0..12).map(|k| ("text/csv", ["a long name for a table 1.csv", "b.csv"][k % 2], &b"1"[..])).collect::<Vec<_>>(), &["INBOX"], 12);
            invite(s, "Lunch", 13);
        },
        |s| s.notifications = false,
    );
    assert!(d.w.sees("report.pdf") && d.w.sees("chart.png") && d.w.sees("invite.ics"), "{:?}", d.w.texts());
    assert_eq!(d.w.texts().iter().filter(|t| *t == icon::EVENT).count(), 2, "at its name and before the date");
    assert!(!d.w.sees(icon::ATTACH), "the paper clip is for the denser lists");
    d.w.shot("files-1");
    // nothing more is asked about them
    let again = d.units(|d| {
        d.w.key("F5");
        d.calm();
        d.w.run(5.0);
    });
    assert!(again < 50.0, "{again} units for a refresh");
    // a click on a name shows the file, and the conversation stays as it is
    d.w.tap("chart.png");
    assert!(d.w.until(10.0, |a| a.preview.is_some()));
    d.w.run(1.5);
    d.w.shot("files-2");
    assert!(d.app().open.is_none() && d.row("Report").unwrap().unread());
    d.w.key("Escape");
    d.w.run(0.3);
    assert!(d.app().preview.is_none() && d.app().open.is_none());
    // the rows still go where they belong
    d.w.tap("Subject 5");
    d.calm();
    assert_eq!(d.app().open.is_some(), true);
    d.w.key("Escape");
    d.w.press('u');
    d.w.run(0.3);
    // a new one
    let new = d.units(|d| {
        d.g.now().mail_with("Bob <bob@x.com>", "Fresh", &[("application/zip", "fresh.zip", b"PK")], &["INBOX", "UNREAD"], 0);
        assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].subject == "Fresh")));
        d.calm();
        d.w.until_seen(10.0, "fresh.zip");
    });
    assert!(new < 160.0, "{new} units for a new mail with a file");
    // denser: a paper clip and a calendar page
    d.w.app.s.density = crate::config::Density::Comfortable;
    d.w.run(0.3);
    assert!(!d.w.sees("report.pdf") && d.w.sees(icon::ATTACH));
    assert_eq!(d.w.texts().iter().filter(|t| *t == icon::EVENT).count(), 1);
    assert_eq!(d.w.texts().iter().filter(|t| *t == icon::ATTACH).count(), 3, "Digest has none");
    d.w.shot("files-3");
}

impl Desk {
    /// Opens the conversation, and waits for its invitation.
    fn open_invitation(&mut self, subject: &str) {
        self.w.tap(subject);
        assert!(self.w.until(10.0, |a| a.shown_now().is_some()));
        self.calm();
        self.w.run(0.5);
    }

    fn back(&mut self) {
        self.w.press('u');
        self.w.run(0.3);
    }

    fn said(&self) -> Option<Answer> {
        self.app().invites.values().flatten().next().and_then(|i| i.mine)
    }
}

/// The usual case: Google has put the event into the calendar.
#[test]
fn an_invitation_is_answered() {
    let mut d = desk(
        "invited",
        |s| {
            let uid = invite(s, "Lunch", 5);
            s.event(&uid, "Lunch", tomorrow(15), 45, "ron@x.com");
            s.event("dentist@google.com", "Dentist", tomorrow(9), 30, "clinic@x.com");
            mails(s, 3);
        },
        |s| s.undo_send = 5,
    );
    // (the calendar can't be reached at first)
    d.g.trouble("primary/events", &[Trouble::Status(400, "Bad Request")]);
    d.open_invitation("Invitation: Lunch");
    assert!(d.w.sees("Couldn't load your day. Try again") && d.w.sees("Maybe") && !d.w.sees("Dentist"), "{:?}", d.w.texts());
    d.w.tap("Couldn't load your day. Try again");
    d.calm();
    d.w.run(0.3);
    for t in ["Lunch", "Ron Cohen", "Noa Levi", "Dentist", "On your Google Calendar", "Yes", "No", "Maybe"] {
        assert!(d.w.sees(t), "{t}: {:?}", d.w.texts());
    }
    d.w.shot("invite-1");
    d.w.tap("Yes");
    d.calm();
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "Your answer was sent: Yes");
    {
        let g = d.g.now();
        assert_eq!((g.answer_to("lunch@google.com").as_str(), g.told.len(), g.sent().len(), g.drafts.len()), ("accepted", 1, 0, 0), "Google Calendar tells the organizer");
        let guests = g.events[0]["attendees"].as_array().unwrap();
        assert_eq!((guests.len(), &guests[0]["responseStatus"]), (2, &serde_json::json!("accepted")), "the others are still there");
    }
    // the same once more does nothing; another answer replaces it
    d.w.tap("Yes");
    d.w.run(0.3);
    assert_eq!(d.g.now().told.len(), 1);
    d.w.tap("Maybe");
    d.calm();
    assert_eq!((d.g.now().answer_to("lunch@google.com").as_str(), d.said()), ("tentative", Some(Answer::Maybe)));
    // answered on the phone: that's what's shown the next time
    d.back();
    for a in d.g.now().events[0]["attendees"].as_array_mut().unwrap() {
        if a["self"] == true {
            a["responseStatus"] = "declined".into();
        }
    }
    d.open_invitation("Invitation: Lunch");
    assert_eq!(d.said(), Some(Answer::No));
    // trouble: it says so, and a second try goes through
    d.g.trouble("PATCH", &[Trouble::Status(400, "Bad Request"), Trouble::Status(400, "Bad Request")]);
    d.w.tap("Yes");
    d.calm();
    d.w.run(0.3);
    assert!(d.w.toast().starts_with("Your answer wasn't sent."), "{}", d.w.toast());
    assert_eq!(d.said(), Some(Answer::No), "it's still what it was");
    d.w.shot("invite-2");
    d.w.tap("Try again");
    d.calm();
    d.w.run(0.3);
    assert!(d.w.toast().starts_with("Your answer wasn't sent."));
    d.w.tap("Try again");
    d.calm();
    assert_eq!((d.g.now().answer_to("lunch@google.com").as_str(), d.said()), ("accepted", Some(Answer::Yes)));
}

/// It isn't in the calendar: it's put there, and the organizer gets a mail.
#[test]
fn an_invitation_that_is_only_a_mail() {
    let mut d = desk(
        "uninvited",
        |s| {
            invite(s, "Lunch", 5);
            invite(s, "Dinner", 6);
        },
        |s| s.undo_send = 5,
    );
    d.open_invitation("Invitation: Lunch");
    d.w.tap("Yes");
    d.calm();
    d.gone();
    {
        let g = d.g.now();
        assert_eq!((g.events.len(), g.answer_to("lunch@google.com").as_str(), g.told.len()), (1, "accepted", 0));
        assert_eq!(g.events[0]["organizer"]["email"], "ron@x.com");
    }
    let sent = d.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].to[0].email.as_str(), sent[0].subject.as_str()), ("ron@x.com", "Accepted: Lunch"));
    d.w.run(8.0);
    assert_eq!(d.sent().len(), 1, "once");
    // "No" doesn't put it in
    d.back();
    d.open_invitation("Invitation: Dinner");
    d.w.tap("No");
    d.calm();
    d.gone();
    assert_eq!(d.g.now().events.len(), 1);
    assert_eq!(d.sent().len(), 2);
    assert_eq!(d.sent()[1].subject, "Declined: Dinner");
}

/// The account didn't allow the app to use its calendar: everything goes by mail.
#[test]
fn an_invitation_without_a_calendar() {
    let mut d = desk(
        "nocalendar",
        |s| {
            s.no_calendar = true;
            invite(s, "Lunch", 5);
        },
        |s| s.undo_send = 5,
    );
    d.open_invitation("Invitation: Lunch");
    assert!(d.w.sees("Sign in again to see your day here"));
    assert_eq!(d.app().accts[0].error, None, "the account itself is fine");
    // taken back
    d.w.tap("Maybe");
    d.w.until_seen(20.0, "Your answer was sent");
    assert_eq!(d.said(), Some(Answer::Maybe));
    d.w.shot("invite-3");
    d.w.tap("Undo");
    d.w.run(0.3);
    assert_eq!(d.said(), None);
    d.w.run(8.0);
    d.calm();
    assert_eq!((d.sent().len(), d.drafts().len(), d.app().composes.len()), (0, 0, 0));
    // refused by Gmail
    d.g.trouble("drafts/send", &[Trouble::Status(400, "Recipient address required")]);
    d.w.tap("Yes");
    assert!(d.w.until(20.0, |a| a.toasts.iter().any(|t| t.text == "Your answer wasn't sent. Please specify at least one recipient.")), "{}", d.w.toast());
    assert_eq!((d.said(), d.app().composes.len()), (None, 0));
    d.calm();
    // offline: it waits, and goes out once
    d.g.now().offline = true;
    d.w.tap("Yes");
    assert!(d.w.until(30.0, |a| a.sends.iter().any(|s| s.waits())));
    d.w.run(0.3);
    assert!(d.w.toast().starts_with("You're offline. The answer is sent when"), "{}", d.w.toast());
    d.w.run(10.0);
    d.g.now().offline = false;
    d.gone();
    let sent = d.sent();
    assert_eq!(sent.len(), 1);
    let raw = String::from_utf8(d.g.now().sent()[0].raw.clone()).unwrap();
    assert!(raw.contains("text/calendar; charset=UTF-8; method=REPLY") || raw.contains("method=REPLY"), "{raw}");
    let reply = crate::ics::parse(sent[0].calendar.as_deref().or(Some(&reply_of(&raw))).unwrap()).unwrap();
    assert_eq!((reply.uid.as_str(), reply.kind, reply.guests.len(), reply.guests[0].answer.as_str()), ("lunch@google.com", crate::ics::Kind::Answer, 1, "ACCEPTED"));
    assert_eq!(reply.guests[0].who.email, d.me);
    // it's remembered on this PC (Google doesn't know)
    let mine: Vec<_> = d.app().local.answers.iter().filter(|a| a.0 == d.me).collect();
    assert_eq!((mine.len(), mine[0].2), (1, Answer::Yes));
}

/// The calendar part of a mail.
fn reply_of(raw: &str) -> String {
    let m = crate::fake::Msg { raw: raw.as_bytes().to_vec(), ..Default::default() };
    let v = crate::fake::to_json(&m);
    let mut found = String::new();
    fn go(v: &serde_json::Value, raw: &[u8], out: &mut String) {
        if v["mimeType"] == "text/calendar" {
            let b = crate::fake::attachment(raw, v["body"]["attachmentId"].as_str().unwrap()).unwrap();
            *out = String::from_utf8(crate::ics::unfold(&b)).unwrap();
        }
        v["parts"].as_array().into_iter().flatten().for_each(|p| go(p, raw, out));
    }
    go(&v["payload"], raw.as_bytes(), &mut found);
    found
}

/// Events that can't be answered: cancelled, the user's own, a ticket, somebody's answer.
#[test]
fn events_of_other_kinds() {
    let mut d = desk(
        "events",
        |s| {
            let gone = invitation(s, "CANCEL", "gone@google.com", "Gone", tomorrow(11), "");
            s.mail_with("Ron Cohen <ron@x.com>", "Canceled: Gone", &[("text/calendar", "", gone.as_bytes())], &["INBOX"], 1);
            let ticket = invitation(s, "PUBLISH", "ticket@shop.com", "Concert", tomorrow(20), "LOCATION:Main Hall\\, 1 Hall Street");
            s.mail_with("Shop <shop@x.com>", "Your ticket", &[("text/calendar", "ticket.ics", ticket.as_bytes())], &["INBOX"], 2);
            let answer = invitation(s, "REPLY", "mine@google.com", "Mine", tomorrow(12), "");
            s.mail_with("Noa <noa@x.com>", "Accepted: Mine", &[("text/calendar", "", answer.as_bytes())], &["INBOX"], 3);
            // one day of a series
            let day = invitation(s, "REQUEST", "weekly@google.com", "Weekly", tomorrow(10), &format!("RECURRENCE-ID:{}", tomorrow(10).to_utc().format("%Y%m%dT%H%M%SZ")));
            s.mail_with("Ron Cohen <ron@x.com>", "Updated: Weekly", &[("text/calendar", "", day.as_bytes())], &["INBOX"], 4);
            s.event("weekly@google.com", "Weekly", tomorrow(10) - Duration::days(7), 30, "ron@x.com");
            s.events[0]["recurrence"] = serde_json::json!(["RRULE:FREQ=WEEKLY"]);
        },
        |s| s.undo_send = 5,
    );
    d.open_invitation("Canceled: Gone");
    assert!(d.w.sees("This event was cancelled") && !d.w.sees("Yes") && !d.w.sees("Maybe"), "{:?}", d.w.texts());
    d.w.shot("event-cancelled");
    d.back();
    d.open_invitation("Your ticket");
    assert!(d.w.sees("Concert") && d.w.sees("Main Hall, 1 Hall Street") && d.w.sees("Directions") && !d.w.sees("Maybe"), "{:?}", d.w.texts());
    d.w.shot("event-ticket");
    d.w.tap("Add to calendar");
    d.calm();
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "Added to your Google Calendar.");
    assert!(d.w.sees("In your calendar"), "{:?}", d.w.texts());
    assert_eq!(d.g.now().events.iter().map(|e| e["summary"].clone()).collect::<Vec<_>>(), ["Weekly", "Concert"]);
    d.back();
    // somebody's answer is only a mail
    d.open_invitation("Accepted: Mine");
    assert!(!d.w.sees("On your Google Calendar"));
    d.back();
    // only that day is answered
    d.open_invitation("Updated: Weekly");
    d.w.tap("No");
    d.calm();
    let g = d.g.now();
    assert_eq!((g.told.len(), g.events.len(), g.events[0]["attendees"][1]["responseStatus"].clone()), (1, 3, serde_json::json!("needsAction")));
    assert!(g.told[0].starts_with("weekly_"), "{:?}", g.told);
    assert_eq!(g.answer_to("weekly@google.com"), "declined");
}
