//! More of the whole app against the stand-in (see apptest.rs): Settings, by mouse. Each thing
//! there does what it says.

use crate::app::{Act, Page};
use crate::apptest::{Desk, desk, mails};
use crate::fake::{State, Trouble};
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{pos2, vec2};
use serde_json::json;

impl Desk {
    /// Something written on the settings page, scrolled to. (Not what's in the left column.)
    fn on_page(&mut self, text: &str) -> egui::Rect {
        self.w.hover(pos2(800.0, 500.0));
        for k in 0..40 {
            let seen = self.w.seen().into_iter().filter(|t| t.0 == text && t.1.left() > 260.0 && t.1.top() > 175.0 && t.1.bottom() < 850.0).map(|t| t.1).last();
            if let Some(r) = seen {
                return r;
            }
            // (from the top on)
            self.w.wheel(if k == 0 { 9000.0 } else { -260.0 });
            self.w.run(0.5);
        }
        panic!("no {text:?} in the settings: {:?}", self.w.texts());
    }

    fn set(&mut self, text: &str) {
        let r = self.on_page(text);
        self.w.click(r.center());
        self.w.run(0.5);
    }

    /// Picks something in the drop-down list that's `right` of this text.
    fn choose(&mut self, by: &str, right: f32, what: &str) {
        let r = self.on_page(by);
        self.w.click(pos2(r.right() + right, r.center().y));
        self.w.run(0.6);
        self.w.tap(what);
        self.w.run(0.8);
    }

    fn settings(&mut self, tab: &str) {
        self.w.app.acts.push(Act::Settings);
        self.w.run(1.2);
        let p = self.w.seen().into_iter().find(|t| t.0 == tab && t.1.left() > 256.0 && t.1.top() < 170.0).expect("the tab").1.center();
        self.w.click(p);
        self.w.run(0.8);
    }

    pub(crate) fn look(&mut self, f: Folder) {
        self.go(f);
        self.w.run(1.2);
    }
}

fn mailbox(s: &mut State) {
    mails(s, 30);
    let me = s.me.clone();
    let date = s.clock() - 30_000;
    s.put(&format!("From: Shop <shop@x.com>\r\nTo: {me}\r\nSubject: With a picture\r\nMessage-ID: <pic@x.com>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Look at this:</p><img src=\"http://127.0.0.1:9/big.png\" width=\"200\" height=\"90\">"), None, &["INBOX"], date);
}

#[test]
fn what_is_set_happens() {
    let mut d = desk("settings", mailbox, |_| {});
    let line = |d: &Desk, s: &str| d.w.seen().into_iter().find(|t| t.0 == s || t.0.starts_with(&format!("{s} "))).map(|t| t.1.center()).unwrap_or_else(|| panic!("no {s}"));
    let gap = |d: &Desk| line(d, "Subject 2").y - line(d, "Subject 1").y;
    let (wide, all) = (gap(&d), d.rows().len());
    assert_eq!(all, 31);
    assert!(d.w.sees("Text of mail 2"));

    // how the list looks
    d.settings("General");
    d.w.shot("settings-general");
    d.set("Compact");
    d.set("No snippets");
    d.set("Disable hover actions");
    d.set("Show it");
    d.set("Show markers (the tag shapes before the senders, yellow when Gmail thinks a conversation is important)");
    d.look(Folder::All);
    assert!(gap(&d) < wide - 4.0, "{} {wide}", gap(&d));
    assert!(!d.w.texts().iter().any(|t| t.contains("Text of mail 2")));
    assert!(d.w.texts().iter().filter(|t| *t == "Inbox").count() > 3, "{:?}", d.w.texts());
    let p = line(&d, "Subject 2");
    let star = d.w.seen().into_iter().find(|t| t.0 == icon::STAR && (t.1.center().y - p.y).abs() < 6.0).expect("its star").1.center();
    let marker = |d: &mut Desk| {
        d.w.hover(star + vec2(30.0, 0.0));
        d.w.run(1.5);
        d.w.sees("Click to teach Gmail this conversation is important.")
    };
    assert!(marker(&mut d), "{:?}", d.w.texts());
    d.w.hover(p + vec2(200.0, 0.0));
    d.w.run(0.5);
    assert!(!d.w.seen().iter().any(|t| t.0 == icon::ARCHIVE && t.1.top() > 120.0), "hover buttons");
    d.w.shot("settings-list");
    d.settings("General");
    d.set("Default");
    d.set("Show snippets");
    d.set("Enable hover actions");
    d.set("Hide the \"Inbox\" label on conversations in All Mail, labels and search");
    d.set("No markers");
    d.look(Folder::All);
    assert_eq!(gap(&d), wide);
    assert!(d.w.sees("Text of mail 2") && !marker(&mut d));
    d.w.hover(p + vec2(150.0, 0.0));
    d.w.run(0.5);
    assert!(d.w.seen().iter().any(|t| t.0 == icon::ARCHIVE && t.1.top() > 120.0), "no hover buttons");

    // how much of it
    d.settings("General");
    d.choose("Show", 40.0, "25");
    d.look(Folder::All);
    assert_eq!(d.rows().len(), 25);
    assert!(d.w.sees("1–25 of 31"), "{:?}", d.w.texts());

    // the page beside the list
    d.settings("General");
    d.set("Right of inbox");
    d.look(Folder::All);
    d.w.tap("Subject 4");
    d.calm();
    assert!(d.w.sees("Text of mail 4.") && d.w.sees("Subject 3"));
    d.settings("General");
    d.set("No split");
    d.look(Folder::All);
    d.w.tap("Subject 4");
    d.calm();
    assert!(d.w.sees("Text of mail 4.") && !d.w.sees("Subject 3"));

    // what comes after archiving
    let archived = |d: &mut Desk, open: &str| {
        d.look(Folder::Inbox);
        d.w.tap(open);
        d.calm();
        d.w.press('e');
        d.calm();
        d.app().open.as_ref().and_then(|id| d.app().acct().unwrap().row(id).map(|t| t.subject.clone()))
    };
    assert_eq!(archived(&mut d, "Subject 10"), None);
    d.settings("General");
    d.set("the next (newer) conversation");
    assert_eq!(archived(&mut d, "Subject 8").as_deref(), Some("Subject 7"));
    d.settings("General");
    d.set("the previous (older) conversation");
    assert_eq!(archived(&mut d, "Subject 6").as_deref(), Some("Subject 7"));
    d.settings("General");
    d.set("back to the list");
    assert_eq!(archived(&mut d, "Subject 5"), None);
}

#[test]
fn what_is_set_for_mail() {
    let mut d = desk("settingsmail", mailbox, |_| {});
    // pictures from a server
    d.w.tap("With a picture");
    d.calm();
    assert!(d.w.sees("Images are not displayed."), "{:?}", d.w.texts());
    d.settings("General");
    d.set("Always display external images");
    d.look(Folder::All);
    d.w.tap("With a picture");
    d.calm();
    assert!(!d.w.sees("Images are not displayed."));

    // a signature, and mail that leaves at once
    d.settings("General");
    let r = d.on_page("Added to new messages from dana.settingsmail@gmail.com");
    d.w.click(pos2(r.left() + 60.0, r.bottom() + 40.0));
    d.w.write("Dana Levi\nTel Aviv");
    d.choose("Send cancellation period:", 40.0, "0");
    assert_eq!(d.app().s.undo_send, 0);
    d.look(Folder::All);
    d.write_to("ron@x.com", "With my name");
    d.w.key("ctrl+Enter");
    assert!(d.w.until(10.0, |a| a.composes.is_empty()));
    d.gone();
    let m = d.sent().pop().expect("the mail");
    assert!(m.text.as_deref().unwrap_or("").contains("Tel Aviv"), "{m:?}");

    // misspelled words
    d.settings("General");
    assert!(d.app().s.spellcheck);
    let r = d.on_page("Underline misspelled words while writing");
    d.w.click(pos2(r.left() + 5.0, r.bottom() + 16.0));
    d.w.run(0.3);
    assert!(!d.app().s.spellcheck, "Off");
    d.set("Underline misspelled words while writing");
    assert!(d.app().s.spellcheck);

    // the button that sends and archives
    d.set("Show \"Send & Archive\" button in reply");
    assert!(d.app().s.send_archive);
    d.set("Hide \"Send & Archive\" button in reply");
    assert!(!d.app().s.send_archive);

    // the shortcuts
    d.set("Show keyboard shortcuts");
    assert!(d.w.sees("Keyboard shortcuts") && d.app().popup.is_some());
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.app().popup.is_none() && d.app().page == Page::Settings);

    // the colors, which have a page of their own ...
    d.set("Light");
    assert!(!d.app().pal.dark && d.w.sees("Gmail"));
    d.set("Choose a theme");
    assert!(d.w.sees("Gradients") && d.w.sees("Afterglow"), "{:?}", d.w.texts());
    let was = d.app().pal.accent;
    d.set("Forest");
    assert!(d.app().pal.accent != was && d.app().s.colors == "forest", "{}", d.app().s.colors);
    d.w.shot("settings-forest");
    d.set("Lagoon");
    assert!(d.app().pal.sweeps() && d.app().s.colors == "lagoon");
    d.set("Dark");
    assert!(d.app().pal.dark && d.app().pal.sweeps());
    d.w.shot("settings-lagoon");
    // ... and bigger
    d.settings("General");
    assert!(d.w.sees("Lagoon"));
    let r = d.on_page("100%");
    d.w.click(r.center());
    d.w.run(0.6);
    d.w.tap("125%");
    d.w.run(0.6);
    assert!((d.app().s.zoom - 1.25).abs() < 0.01 && (d.w.ctx.zoom_factor() - 1.25).abs() < 0.01);
    d.w.key("ctrl+0");
    d.w.run(0.6);
    assert!((d.app().s.zoom - 1.0).abs() < 0.01 && (d.w.ctx.zoom_factor() - 1.0).abs() < 0.01);
}

/// The kind of inbox is chosen in Settings, which stay open; then the inbox has tabs, or none.
#[test]
fn the_kind_of_inbox() {
    let mut d = desk(
        "inboxkind",
        |s| {
            mails(s, 5);
            s.mail_from("Shop <shop@x.com>", "Spring sale", "Everything must go.", None, &["INBOX", "UNREAD", "CATEGORY_PROMOTIONS"], 1);
            // (there's no tab for these: they're in Primary)
            s.mail_from("List <list@x.com>", "From a forum", "Digest 12", None, &["INBOX", "CATEGORY_FORUMS"], 2);
            s.mail_from("Noa <noa@x.com>", "A personal one", "Hi!", None, &["INBOX", "CATEGORY_PERSONAL"], 3);
        },
        |_| {},
    );
    d.look(Folder::Inbox);
    assert_eq!(d.rows().len(), 8);
    assert!(!d.w.sees("Promotions"));
    d.settings("Inbox");
    d.set("Primary, Promotions, Social, Updates tabs");
    d.calm();
    assert!(d.app().page == Page::Settings && d.w.sees("Inbox type:"));
    d.w.shot("settings-inbox");
    d.look(Folder::Inbox);
    assert!(d.w.sees("Primary") && d.w.sees("Promotions") && d.w.sees("Social"), "{:?}", d.w.texts());
    assert_eq!(d.rows().len(), 7);
    assert!(d.w.sees("From a forum") && d.w.sees("A personal one") && !d.w.sees("Spring sale"));
    let tab = d.w.seen().into_iter().find(|t| t.0 == "Promotions" && t.1.left() > 256.0).unwrap().1.center();
    d.w.click(tab);
    d.calm();
    assert_eq!(d.rows(), ["Spring sale"]);
    d.w.shot("inbox-tab");
    // ... and back, from inside a tab
    d.settings("Inbox");
    d.set("One inbox, no tabs (default)");
    d.calm();
    assert!(d.app().page == Page::Settings);
    d.look(Folder::Inbox);
    assert_eq!(d.rows().len(), 8);
    assert!(!d.w.seen().iter().any(|t| t.0 == "Promotions" && t.1.left() > 256.0));
    // where the app starts and a click on its name goes: the last inbox, or always All Mail
    for (what, to) in [("All Mail", Folder::All), ("The inbox you were in last (All inboxes, All Mail or Inbox)", Folder::Inbox)] {
        d.look(Folder::Inbox);
        d.settings("Inbox");
        d.set(what);
        d.w.shot("settings-start");
        d.name();
        assert_eq!((&d.app().folder, d.app().page == Page::Mail), (&to, true), "{what}");
    }
}

#[test]
fn the_vacation_responder() {
    let day = |n: i64| (chrono::Local::now() + chrono::Duration::days(n)).timestamp_millis().to_string();
    let was = json!({ "enableAutoReply": true, "responseSubject": "Away until Monday", "responseBodyHtml": "<div>I'm <b>away</b>.</div>", "restrictToContacts": true, "restrictToDomain": false, "startTime": day(-1), "endTime": day(3) });
    let mut d = desk(
        "vacation",
        |s| {
            mails(s, 5);
            s.vacation = was.clone();
        },
        |_| {},
    );
    // a line at the top says so, also over an open mail
    assert!(d.w.sees("Away until Monday") && d.w.sees("End now"), "{:?}", d.w.texts());
    d.w.shot("away");
    d.w.tap("Subject 2");
    d.calm();
    assert!(d.w.sees("Away until Monday") && d.w.sees("Text of mail 2."));
    d.w.shot("away-open");
    d.w.tap("Vacation settings");
    d.w.run(0.3);
    d.calm();
    d.w.run(1.0);
    assert!(d.app().page == Page::Settings);
    let row = d.w.at("Vacation responder:");
    assert!((150.0..500.0).contains(&row.y), "{row}");
    assert!(d.w.sees("I'm away."), "{:?}", d.w.texts());
    d.w.shot("vacation");
    // ended: the rest of it stays
    d.w.tap("End now");
    d.w.run(0.3);
    d.calm();
    let mut off = was.clone();
    off["enableAutoReply"] = json!(false);
    assert_eq!(d.g.now().vacation, off);
    assert_eq!(d.w.toast(), "Your vacation responder is off.");
    assert!(!d.w.sees("End now"));

    // on again: from this day on, for everybody
    d.set("Vacation responder on");
    d.set("Only send a response to people in my Contacts");
    let r = d.on_page("I'm away.");
    d.w.click(r.center());
    d.w.key("ctrl+A");
    d.w.write("Back on Monday");
    d.set("Save changes");
    d.calm();
    let v = d.g.now().vacation.clone();
    assert_eq!((v["enableAutoReply"].as_bool(), v["restrictToContacts"].as_bool(), v["responseBodyPlainText"].as_str(), v.get("responseBodyHtml")), (Some(true), Some(false), Some("Back on Monday"), None));
    assert_eq!(d.w.said(), "Your vacation responder is on.");
    assert!(d.w.sees("End now"));

    // without the permission Google asks for: what to do about it
    d.g.trouble("PUT /gmail/v1/users/me/settings/vacation", &[Trouble::Status(403, "Request had insufficient authentication scopes.")]);
    d.w.tap("End now");
    d.calm();
    d.w.shot("vacation-refused");
    assert!(d.app().popup.is_some() && d.w.sees("Sign in again"), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(d.w.sees("End now"), "it's still on");
}

/// What couldn't be loaded isn't shown as if it were empty: saved, that would be the end of it.
#[test]
fn a_vacation_responder_that_did_not_load() {
    let mut d = desk(
        "vacationlost",
        |s| {
            mails(s, 3);
            s.vacation = json!({ "enableAutoReply": false, "responseSubject": "Away", "responseBodyPlainText": "My old text" });
        },
        |_| {},
    );
    d.g.trouble("settings/vacation", &[Trouble::Status(400, "Mail service not enabled")]);
    d.settings("General");
    let r = d.on_page("Vacation responder:");
    d.calm();
    assert!(d.w.texts().iter().any(|t| t.starts_with("Couldn't load it.")), "{:?} {r}", d.w.texts());
    assert!(!d.w.sees("Save changes"));
    d.w.shot("vacation-lost");
    d.set("Try again");
    d.calm();
    d.on_page("My old text");
    d.on_page("Save changes");
    // turned on with nothing to say
    d.set("Vacation responder on");
    for t in ["My old text", "Away"] {
        let r = d.on_page(t);
        d.w.click(r.center());
        d.w.key("ctrl+A");
        d.w.key("Delete");
    }
    d.set("Save changes");
    assert_eq!(d.w.toast(), "Please write a subject or a message for your vacation responder.");
    assert_eq!(d.g.now().vacation["enableAutoReply"], json!(false));
}

/// Notifications: what's chosen for each account.
#[test]
fn notifications_chosen() {
    let mut d = desk("settingsbell", |s| mails(s, 3), |s| s.notifications = true);
    d.settings("Notifications");
    let me = d.me.clone();
    for (text, mode) in [("All new mail", crate::config::NotifyMode::All), ("Important mail only", crate::config::NotifyMode::Important), ("Off", crate::config::NotifyMode::Off), ("Primary inbox only", crate::config::NotifyMode::Primary)] {
        d.set(text);
        assert!(d.app().s.notify_mode(&me) == mode, "{text}");
    }
    d.set("Play a sound for new mail");
    assert!(!d.app().s.notify_sound);
    d.set("Play a sound for new mail");
    assert!(d.app().s.notify_sound);
    d.set("Show notifications for new mail, even when this window is closed");
    assert!(!d.app().s.notifications);
}

/// The page beside the list: a line of its own for everything in a row, and something to say when
/// nothing is open.
#[test]
fn the_page_beside_the_list() {
    let mut d = desk("beside", |s| mails(s, 30), |s| s.reading_pane = true);
    assert!(d.w.sees("No conversations selected"), "{:?}", d.w.texts());
    let (who, what, text) = (d.w.at("Person 3"), d.w.at("Subject 3"), d.w.at("Text of mail 3."));
    assert!(who.y + 15.0 < what.y && what.y + 15.0 < text.y, "{who} {what} {text}");
    d.w.shot("beside-none");
    // opened, and the list is still there
    d.w.tap("Subject 3");
    d.calm();
    assert!(d.w.sees("Reply") && d.w.sees("Subject 4") && !d.w.sees("No conversations selected"));
    d.w.hover(d.w.at("Subject 5"));
    d.w.run(0.6);
    d.w.shot("beside");
    // a row's own buttons
    let y = d.w.at("Person 5").y;
    let bin = d.w.seen().into_iter().find(|t| t.0 == icon::DELETE && (t.1.center().y - y).abs() < 8.0).expect("its buttons").1.center();
    d.w.click(bin);
    d.calm();
    assert!(d.labels("Subject 5").contains("TRASH"), "{} {bin} {:?}", d.labels("Subject 5"), d.w.said());
    assert!(!d.w.sees("Subject 5"), "{:?}", d.w.texts());
    assert!(d.w.sees("Reply"));
    // the next one by keyboard, and closed
    d.w.press('j');
    d.calm();
    let open = |d: &Desk| d.app().open.as_ref().and_then(|id| d.app().acct().unwrap().row(id).map(|t| t.subject.clone()));
    assert_eq!(open(&d).as_deref(), Some("Subject 4"));
    d.w.press('u');
    d.w.run(1.2);
    assert!(d.w.sees("No conversations selected"));
    d.check(&["Person 7", "Person 8"]);
    d.w.run(0.6);
    assert!(d.w.sees("2 conversations selected"));
    d.check(&["Person 7", "Person 8"]);
    // the line between them is moved
    let at = 256.0 + ((1400.0f32 - 272.0) * d.app().s.split).round();
    let was = d.w.at("No conversations selected").x;
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    d.w.hover(pos2(at + 2.0, 500.0));
    d.w.frame(vec![button(pos2(at + 2.0, 500.0), true)]);
    d.w.hover(pos2(at + 40.0, 500.0));
    d.w.hover(pos2(at + 150.0, 500.0));
    d.w.frame(vec![button(pos2(at + 150.0, 500.0), false)]);
    d.w.run(0.5);
    assert!((d.w.at("No conversations selected").x - was - 75.0).abs() < 4.0, "{was} {}", d.w.at("No conversations selected").x);
    // no room for two
    d.w.resize(760.0, 560.0);
    d.w.run(0.6);
    assert!(!d.w.sees("No conversations selected") && d.w.texts().iter().any(|t| t.starts_with("Subject 3 - ")));
}

/// In a small window everything on the pages has room, and each page starts at its top.
#[test]
fn settings_in_a_small_window() {
    let mut d = desk("smallset", |s| {
        mails(s, 3);
        s.labels.push(json!({ "id": "Label_5", "name": "A label with quite a long name, longer than there is room for", "type": "user" }));
        s.filters.push(json!({ "id": "f1", "criteria": { "from": "somebody.with.a.long.address@example.com", "subject": "all kinds of words to look for" }, "action": { "removeLabelIds": ["INBOX"], "addLabelIds": ["STARRED"] } }));
    }, |s| s.reading_pane = false);
    d.w.app.acts.push(Act::Settings);
    d.w.run(1.2);
    for (w, h) in [(760.0f32, 560.0f32), (700.0, 520.0), (1000.0, 600.0)] {
        d.w.resize(w, h);
        d.w.run(0.4);
        for (tab, first) in [("General", "Theme:"), ("Labels", "Create new label"), ("Inbox", "Inbox type:"), ("Accounts", "Signed-in accounts"), ("Filters and Blocked Addresses", "The following filters"), ("Notifications", "Desktop notifications:"), ("Themes", "Theme:")] {
            let p = d.w.seen().into_iter().find(|t| t.0 == tab && t.1.left() > 256.0 && t.1.top() < 230.0).unwrap_or_else(|| panic!("no {tab}: {:?}", d.w.texts())).1.center();
            d.w.click(p);
            d.w.run(0.6);
            assert!(d.w.sees(first), "{w}: {tab} doesn't start at its top: {:?}", d.w.texts());
            // (the page has 16 px beside it and 24 px in it)
            let edge = w - 16.0 - 24.0 + 1.0;
            let mut last = String::new();
            for _ in 0..30 {
                let out: Vec<_> = d.w.seen().into_iter().filter(|t| t.1.left() > 256.0 && t.1.top() > 100.0 && t.1.right() > edge).collect();
                assert!(out.is_empty(), "{w}: {tab}: this sticks out over {edge}: {out:?}");
                // (what's too wide makes the whole page wider: then it's where the window's edge should be)
                let bg = d.app().pal.bg;
                assert_eq!(d.w.color(pos2(w - 8.0, 300.0)), [bg.r(), bg.g(), bg.b()], "{w}: {tab} is wider than its page: {:?}", d.w.texts());
                if tab == "General" && d.w.sees("First day:") {
                    d.w.shot(&format!("settings-small-{w}"));
                }
                let now = format!("{:?}", d.w.seen());
                if now == last {
                    break;
                }
                last = now;
                d.w.hover(pos2(w - 100.0, h - 100.0));
                d.w.wheel(-200.0);
                d.w.run(0.5);
            }
        }
    }
    // and so does the page when it's opened again
    d.w.click(d.w.seen().into_iter().find(|t| t.0 == "General" && t.1.left() > 256.0).unwrap().1.center());
    d.w.run(0.5);
    d.w.hover(pos2(800.0, 500.0));
    d.w.wheel(-600.0);
    d.w.run(0.6);
    assert!(!d.w.sees("Theme:"));
    d.go(Folder::Inbox);
    d.w.run(0.8);
    d.w.app.acts.push(Act::Settings);
    d.w.run(0.8);
    assert!(d.w.sees("Theme:"), "{:?}", d.w.texts());
}

/// A folder from under "More" is in sight while it's open.
#[test]
fn a_folder_under_more() {
    let mut d = desk(
        "undermore",
        |s| {
            mails(s, 3);
            s.labels.push(json!({ "id": "Label_5", "name": "Hidden one", "type": "user", "labelListVisibility": "labelHide" }));
        },
        |_| {},
    );
    let left = |d: &Desk, name: &str| d.w.seen().iter().any(|t| t.0 == name && t.1.left() < 250.0);
    assert!(!left(&d, "Trash") && !left(&d, "Hidden one"));
    d.look(Folder::Label(TRASH.into()));
    assert!(left(&d, "Trash") && left(&d, "More") && !left(&d, "Spam"));
    d.w.shot("trash-open");
    d.look(Folder::Label("Label_5".into()));
    assert!(left(&d, "Hidden one") && !left(&d, "Trash"));
    d.look(Folder::All);
    assert!(!left(&d, "Hidden one"));
}

/// The buttons on the row the mouse is over.
#[test]
fn the_buttons_on_a_row() {
    let mut d = desk("rowbuttons", |s| mails(s, 9), |_| {});
    let press = |d: &mut Desk, subject: &str, what: &str| {
        let p = d.w.at(&format!("{subject} "));
        d.w.hover(p);
        d.w.run(0.3);
        let b = d.w.seen().into_iter().find(|t| t.0 == what && t.1.left() > 1100.0 && (t.1.center().y - p.y).abs() < 8.0).unwrap_or_else(|| panic!("{subject}: {:?}", d.w.texts())).1.center();
        d.w.click(b);
        d.w.run(0.3);
        d.calm();
    };
    press(&mut d, "Subject 2", icon::DELETE);
    assert!(d.labels("Subject 2").contains("TRASH"), "{}", d.labels("Subject 2"));
    press(&mut d, "Subject 4", icon::ARCHIVE);
    assert_eq!(d.labels("Subject 4"), "");
    press(&mut d, "Subject 5", icon::UNREAD);
    assert!(d.labels("Subject 5").contains("UNREAD"));
    press(&mut d, "Subject 5", icon::READ);
    assert!(!d.labels("Subject 5").contains("UNREAD"));
    press(&mut d, "Subject 7", icon::CLOCK);
    assert!(d.w.sees("Snooze until…"), "{:?}", d.w.texts());
    assert!(d.app().open.is_none(), "none of them opens it");
}

/// Those no other test touches.
#[test]
fn the_other_settings() {
    let mut d = desk("settingsrest", mailbox, |_| {});
    d.settings("General");
    for (what, theme) in [("Light", egui::Theme::Light), ("Dark", egui::Theme::Dark)] {
        d.set(what);
        assert_eq!((d.w.ctx.theme(), d.app().pal.dark), (theme, theme == egui::Theme::Dark), "{what}");
    }
    d.set("Same as Windows");
    assert_eq!(d.app().s.theme, crate::config::ThemePref::System);
    d.set("Right of inbox");
    assert!(d.app().s.reading_pane);
    d.set("No split");
    assert!(!d.app().s.reading_pane);
    d.choose("Send cancellation period:", 30.0, "20");
    assert_eq!(d.app().s.undo_send, 20);
    d.w.shot("settings-undo");
    d.set("Ask before displaying external images");
    assert!(!d.app().s.images);
    d.set("Always display external images");
    assert!(d.app().s.images);
    d.set("Off");
    assert!(!d.app().s.spellcheck);

    // the sounds, and a notification to look at
    d.settings("Notifications");
    d.set("Send a test notification");
    assert_eq!(d.w.launched("test notification"), "test notification");
    let me = d.me.clone();
    let play = |d: &mut Desk, k: usize| {
        let p = d.w.seen().into_iter().filter(|t| t.0.ends_with("Play") && t.1.left() > 300.0).nth(k).expect("Play").1.center();
        d.w.click(p);
        d.w.run(0.2);
    };
    d.on_page("Default sound:");
    play(&mut d, 0);
    assert_eq!(d.w.launched("sound "), format!("sound {}", crate::sounds::DEFAULT));
    // (at the end of a long list)
    let r = d.on_page("Default sound:");
    d.w.click(pos2(r.right() + 60.0, r.center().y));
    d.w.run(0.6);
    d.w.hover(pos2(r.right() + 100.0, r.center().y + 120.0));
    for _ in 0..30 {
        d.w.wheel(-300.0);
    }
    d.w.run(0.6);
    d.w.tap("Choose a .wav file…");
    d.w.run(0.8);
    assert_eq!((d.app().s.sound.as_str(), d.w.launched("My own").as_str()), ("file:C:\\Sounds\\My own.wav", "sound file:C:\\Sounds\\My own.wav"));
    d.w.shot("settings-sound");
    // the account's own: none
    d.choose("Sound:", 60.0, "No sound");
    assert_eq!(d.app().s.account_sound.get(&me).map(String::as_str), Some(crate::sounds::NONE));
    assert_eq!(d.app().s.sound_for(&me), crate::sounds::NONE);
}

/// "Turn off notifications" in the helper's menu near the clock, while the window is open: the
/// window doesn't put them back when it saves its settings.
#[test]
fn turned_off_near_the_clock() {
    let mut d = desk("tray", |s| mails(s, 1), |s| s.notifications = true);
    d.w.app.heeds_tray = true;
    for on in [true, false, true, false] {
        // (the other tests write the same file: what's in there may be theirs a moment later)
        let heard = (0..40).any(|_| {
            let mut s = crate::config::Settings::load();
            s.notifications = on;
            s.save();
            d.w.run(2.5);
            d.app().s.notifications == on
        });
        assert!(heard, "{on}");
    }
}
