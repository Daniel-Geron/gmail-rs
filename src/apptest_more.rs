//! More of the whole app against the stand-in (see apptest.rs): everything a filter can do, a
//! day and a time that are typed, scheduling that goes wrong, templates and blocked people.

use crate::app::Act;
use crate::apptest::{Desk, desk, mails};
use crate::apptest_menus::label;
use crate::fake::Trouble;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{pos2, vec2};
use serde_json::{Value, json};

impl Desk {
    /// Settings > Filters and Blocked Addresses.
    fn filters_page(&mut self) {
        self.w.app.acts.push(Act::Settings);
        self.w.run(0.4);
        self.w.tap("Filters and Blocked Addresses");
        self.w.run(0.3);
        self.calm();
    }

    /// "edit" or "delete" of the filter that says this.
    fn filter(&mut self, says: &str, what: &str) {
        let y = self.w.at(says).y;
        let at = self.w.seen().into_iter().filter(|t| t.0 == what).map(|t| t.1.center()).min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs())).unwrap();
        self.w.click(at);
        self.w.run(0.4);
    }

    /// Writes into the box of the form that's right of this.
    fn fill(&mut self, name: &str, text: &str) {
        let at = self.w.at(name);
        self.w.click(at + vec2(260.0, 0.0));
        self.w.key("ctrl+A");
        self.w.write(text);
    }

    /// Whether this line of the form is ticked.
    fn ticked(&self, text: &str) -> bool {
        let at = self.w.find(text).unwrap_or_else(|| panic!("no {text:?}: {:?}", self.w.texts()));
        self.w.seen().into_iter().any(|t| t.0 == icon::BOX_CHECKED && (t.1.center().y - at.center().y).abs() < 8.0 && t.1.right() <= at.left() && at.left() - t.1.right() < 30.0)
    }

    /// What's in the calendar of a date picker: the month it shows.
    fn month(&self) -> String {
        let is = |t: &str| t.split_once(' ').is_some_and(|(m, y)| chrono::NaiveDate::parse_from_str(&format!("1 {m} {y}"), "%d %B %Y").is_ok());
        self.w.texts().into_iter().rfind(|t| is(t)).unwrap_or_default()
    }

    /// Schedules the message being written for a moment in this many seconds.
    fn schedule_in(&mut self, secs: i64) {
        let compose = self.compose().id;
        self.w.app.acts.push(Act::Schedule { compose, at: chrono::Local::now().timestamp() + secs });
        self.w.run(0.3);
    }

    fn waiting(&self) -> usize {
        self.app().local.scheduled.iter().filter(|s| s.acct == self.me).count()
    }

    /// The menu "More options" of the message being written, down to its templates.
    fn templates_menu(&mut self) {
        let c = self.w.at("Send");
        let dots = self.w.seen().into_iter().filter(|t| t.0 == icon::MORE_V && (t.1.center().y - c.y).abs() < 12.0).map(|t| t.1.center()).next_back().expect("More options");
        self.w.click(dots);
        self.w.run(0.3);
        self.w.tap("Templates");
        self.w.run(0.4);
    }
}

/// The labels a filter puts on and takes off.
fn action(f: &Value, k: &str) -> Vec<String> {
    let mut v: Vec<String> = f["action"][k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    v.sort();
    v
}

#[test]
fn every_option_of_a_filter() {
    let mut d = desk(
        "filterall",
        |s| {
            mails(s, 12);
            label(s, "Label_5", "Work");
            s.forwards = vec![("dana.home@x.com".into(), true), ("pending@x.com".into(), false)];
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.filters_page();
    assert!(d.w.sees("You have no filters."));
    d.w.tap("Create a new filter");
    d.w.run(0.4);
    // nothing to look for yet: the button does nothing
    d.w.tap("Create filter");
    d.w.run(0.3);
    assert!(d.w.sees("Includes the words"));
    d.fill("Includes the words", "text");
    d.fill("Doesn't have", "11");
    d.w.tap("Has attachment");
    d.w.tap("Has attachment");
    d.w.shot("filter-form");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.sees("Also apply filter to 11 matching conversations.") && d.w.sees("text -{11}"), "{:?}", d.w.texts());
    d.w.shot("filter-actions");
    // back: what was written is still there, and forward again
    d.w.tap("Back");
    d.w.run(0.3);
    assert!(d.w.sees("Includes the words") && d.w.sees("text"));
    d.fill("Subject", "Subject 1");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.sees("Also apply filter to 2 matching conversations."), "{:?}", d.w.texts());
    // everything that can be ticked
    for t in ["Skip the Inbox (Archive it)", "Mark as read", "Star it", "Never send it to Spam"] {
        d.w.tap(t);
        assert!(d.ticked(t), "{t}");
    }
    // one or the other
    d.w.tap("Always mark it as important");
    d.w.tap("Never mark it as important");
    assert!(!d.ticked("Always mark it as important") && d.ticked("Never mark it as important"));
    d.w.tap("Always mark it as important");
    assert!(d.ticked("Always mark it as important") && !d.ticked("Never mark it as important"));
    // a new label after all not: one that's there
    d.w.tap("Apply the label:");
    d.w.run(0.3);
    d.w.tap("New label…");
    d.w.run(0.3);
    d.w.write("Nothing");
    let at = d.w.at("Apply the label:");
    let x = d.w.seen().into_iter().filter(|t| t.0 == icon::CLOSE && (t.1.center().y - at.y).abs() < 12.0).map(|t| t.1.center()).next().expect("its ×");
    d.w.click(x);
    d.w.run(0.3);
    assert!(!d.ticked("Apply the label:"));
    d.w.tap("Apply the label:");
    d.w.run(0.3);
    d.w.tap("Work");
    d.w.run(0.3);
    d.w.tap("Categorize as:");
    d.w.run(0.3);
    d.w.tap("Social");
    d.w.run(0.3);
    // forwarded to an address that's confirmed, and only those
    d.w.tap("Forward it to:");
    d.w.run(0.3);
    assert!(d.w.sees("dana.home@x.com") && !d.w.sees("pending@x.com"), "{:?}", d.w.texts());
    d.w.tap("dana.home@x.com");
    d.w.run(0.3);
    d.w.tap("Also apply filter to 2 matching conversations.");
    d.w.shot("filter-all");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.w.said(), "Your filter was created.");
    let f = d.g.now().filters[0].clone();
    assert_eq!(f["criteria"], json!({ "subject": "Subject 1", "query": "text", "negatedQuery": "11" }));
    assert_eq!((action(&f, "addLabelIds"), action(&f, "removeLabelIds")), (["CATEGORY_SOCIAL", "IMPORTANT", "Label_5", "STARRED"].map(String::from).to_vec(), ["INBOX", "SPAM", "UNREAD"].map(String::from).to_vec()));
    assert_eq!(f["action"]["forward"], "dana.home@x.com");
    assert_eq!((d.labels("Subject 1").as_str(), d.labels("Subject 11").as_str(), d.labels("Subject 2").as_str()), ("CATEGORY_SOCIAL,IMPORTANT,Label_5,STARRED", "INBOX", "INBOX"));
    let says = "Do this: Skip Inbox, Mark as read, Never send it to Spam, Star it, Apply label \"Work\", Always mark it as important, Categorize as Social, Forward to dana.home@x.com";
    assert!(d.w.texts().iter().any(|t| t == says), "{:?}", d.w.texts());
    d.w.shot("filter-described");
    // changed: each of them taken off again, and deleted instead
    d.filter("Matches: subject:(Subject 1) text -{11}", "edit");
    d.w.tap("Continue");
    d.w.run(0.3);
    d.calm();
    for t in ["Skip the Inbox (Archive it)", "Mark as read", "Star it", "Never send it to Spam", "Always mark it as important", "Apply the label:", "Categorize as:", "Forward it to:"] {
        assert!(d.ticked(t), "{t}");
        d.w.tap(t);
        d.w.run(0.1);
        assert!(!d.ticked(t), "{t}");
    }
    // (with nothing to do it can't be saved)
    d.w.tap("Update filter");
    d.w.run(0.3);
    assert!(d.w.sees("Delete it"));
    d.w.tap("Delete it");
    d.w.tap("Update filter");
    d.w.run(0.3);
    d.calm();
    let all = d.g.now().filters.clone();
    assert_eq!((all.len(), action(&all[0], "addLabelIds"), action(&all[0], "removeLabelIds"), all[0]["action"].get("forward").is_none()), (1, vec!["TRASH".to_string()], vec![], true));
    assert!(d.w.sees("Do this: Delete it"));
    // "Search" shows what it would find; "Cancel" leaves everything alone
    d.filter("Do this: Delete it", "edit");
    d.w.tap("Cancel");
    d.w.run(0.3);
    assert_eq!(d.popup_kind(), "");
    d.filter("Do this: Delete it", "edit");
    d.w.tap("Search");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.app().folder.clone(), d.rows()), (Folder::Search("subject:(Subject 1) text -{11}".into()), vec!["Subject 1".to_string(), "Subject 10".into()]));
    assert_eq!(d.g.now().filters.len(), 1);
}

#[test]
fn filters_that_fail() {
    let mut d = desk(
        "filterbad",
        |s| {
            mails(s, 4);
            s.filters.push(json!({ "id": "f1", "criteria": { "from": "p1@x.com" }, "action": { "addLabelIds": ["STARRED"], "removeLabelIds": [] } }));
        },
        |_| {},
    );
    // they don't load
    d.g.trouble("GET /gmail/v1/users/me/settings/filters", &[Trouble::Status(400, "Mail service not enabled")]);
    d.filters_page();
    assert!(d.w.texts().iter().any(|t| t.starts_with("Couldn't load the filters.")), "{:?}", d.w.texts());
    d.w.shot("filters-lost");
    d.w.tap("Try again");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.sees("Matches: from:(p1@x.com)"));
    // one can't be deleted: it's back in the list
    d.g.trouble("DELETE /gmail/v1/users/me/settings/filters", &[Trouble::Status(400, "Not now")]);
    d.filter("from:(p1@x.com)", "delete");
    d.w.tap("OK");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().toasts.iter().any(|t| t.text.starts_with("Couldn't delete the filter.")), "{}", d.w.said());
    assert!(d.w.sees("Matches: from:(p1@x.com)"), "{:?}", d.w.texts());
    // the permission for it is missing: what to do about it
    d.g.trouble("POST /gmail/v1/users/me/settings/filters", &[Trouble::Status(403, "Request had insufficient authentication scopes.")]);
    let new = |d: &mut Desk, subject: &str| {
        d.w.tap("Create a new filter");
        d.w.run(0.4);
        d.fill("Subject", subject);
        d.w.tap("Create filter");
        d.w.run(0.3);
        d.w.tap("Star it");
        d.w.tap("Create filter");
        d.w.run(0.3);
        d.calm();
    };
    new(&mut d, "One");
    d.w.shot("filter-permission");
    assert!(d.w.sees("Sign in again") && d.w.texts().iter().any(|t| t.contains("one more permission") && t.contains(&d.me)), "{:?}", d.w.texts());
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert_eq!(d.g.now().filters.len(), 1);
    // refused for another reason
    d.g.trouble("POST /gmail/v1/users/me/settings/filters", &[Trouble::Status(400, "Filter already exists")]);
    new(&mut d, "Two");
    assert_eq!(d.w.toast(), "Couldn't create the filter. Gmail's answer was: 400 Filter already exists", "{:?}", d.w.texts());
    // changed, but the old one stays: it says so
    d.g.trouble("DELETE /gmail/v1/users/me/settings/filters", &[Trouble::Status(400, "Not now")]);
    d.filter("from:(p1@x.com)", "edit");
    d.w.tap("Continue");
    d.w.run(0.3);
    d.w.tap("Mark as read");
    d.w.tap("Update filter");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().toasts.iter().any(|t| t.text.starts_with("The changed filter is there, but the old one couldn't be deleted:")), "{:?}", d.app().toasts.iter().map(|t| &t.text).collect::<Vec<_>>());
    // (and it's there)
    assert_eq!(d.g.now().filters.len(), 2);
    // it's there, but can't be used on the mail there is
    d.g.trouble("odify", &[Trouble::Status(400, "Not now")]);
    d.w.tap("Create a new filter");
    d.w.run(0.4);
    d.fill("Subject", "Subject 2");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.calm();
    d.w.tap("Star it");
    d.w.tap("Also apply filter to 1 matching conversation.");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().toasts.iter().any(|t| t.text.starts_with("The filter is there, but it couldn't be applied")), "{:?}", d.app().toasts.iter().map(|t| &t.text).collect::<Vec<_>>());
    assert_eq!(d.labels("Subject 2"), "INBOX");
}

/// "Pick date & time": both can be typed, too.
#[test]
fn a_day_and_a_time() {
    let mut d = desk("pick", |s| mails(s, 4), |_| {});
    let me = d.me.clone();
    d.go(Folder::Inbox);
    d.w.app.cursor = Some(1);
    let id = d.row("Subject 1").unwrap().id;
    d.w.press('b');
    d.w.run(0.3);
    d.w.tap("Pick date & time");
    d.w.run(0.4);
    let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(1);
    let text = crate::find::day_text(tomorrow);
    assert!(d.w.sees(&text), "{:?}", d.w.texts());
    // the arrows of the calendar
    let next = crate::find::day_text(chrono::NaiveDate::from_ymd_opt(2031, 3, 5).unwrap());
    let date = d.w.at(&text);
    d.w.click(date);
    d.w.key("ctrl+A");
    d.w.write("3/5/2031");
    d.w.run(0.1);
    assert_eq!(d.month(), "March 2031", "the calendar follows");
    let r = d.w.find("March 2031").unwrap();
    let arrow = |d: &Desk, ic: &str| d.w.seen().into_iter().filter(|t| t.0 == ic && (t.1.center().y - r.center().y).abs() < 10.0 && t.1.left() > 256.0).map(|t| t.1.center()).last().unwrap();
    let right = arrow(&d, icon::RIGHT);
    d.w.click(right);
    assert_eq!(d.month(), "April 2031");
    let left = arrow(&d, icon::LEFT);
    d.w.click(left);
    d.w.click(left);
    assert_eq!(d.month(), "February 2031");
    assert!(d.w.sees(&next), "looking through the months picks nothing (and once it's left, the day is written the usual way): {:?}", d.w.texts());
    d.w.shot("pick-month");
    // a day of that month
    let day = d.w.seen().into_iter().filter(|t| t.0 == "14").map(|t| t.1.center()).last().unwrap();
    d.w.click(day);
    d.w.run(0.1);
    assert!(d.w.sees("Feb 14, 2031"), "{:?}", d.w.texts());
    // what can't be read says so
    let date = d.w.at("Feb 14, 2031");
    d.w.click(date);
    d.w.key("ctrl+A");
    d.w.write("someday");
    d.w.shot("pick-wrong");
    d.w.tap("Save");
    d.w.run(0.2);
    assert_eq!((d.popup_kind(), d.w.toast().as_str()), ("snooze", "Please enter a date, like Dec 31, 2026."));
    // gone by
    let date = d.w.at("someday");
    d.w.click(date);
    d.w.key("ctrl+A");
    d.w.write("Jan 5, 2020");
    d.w.tap("Save");
    d.w.run(0.2);
    assert_eq!((d.popup_kind(), d.w.toast().as_str()), ("snooze", "Please pick a time in the future."));
    let date = d.w.at("Jan 5, 2020");
    d.w.click(date);
    d.w.key("ctrl+A");
    d.w.write("6 Mar 2031");
    d.w.tap("Save");
    d.w.run(0.3);
    d.calm();
    let until = crate::local::when::from_unix(d.app().local.snooze_of(&me, &id).expect("snoozed").until);
    assert_eq!(until.format("%Y-%m-%d %H:%M").to_string(), "2031-03-06 08:00");

    // the same for sending, with "Cancel"
    d.write_to("ron@x.com", "In time");
    d.w.write("Hello");
    d.w.run(0.2);
    let send = d.w.find("Send").unwrap();
    let menu = pos2(send.right() + 32.0, send.center().y);
    d.w.click(menu);
    d.w.run(0.3);
    d.w.tap("Schedule send");
    d.w.run(0.4);
    assert!(!d.w.sees("Last scheduled time"));
    d.w.tap("Pick date & time");
    d.w.run(0.3);
    d.w.tap("Cancel");
    d.w.run(0.3);
    assert_eq!((d.popup_kind(), d.app().composes.len()), ("", 1));
    d.w.click(menu);
    d.w.run(0.3);
    d.w.tap("Schedule send");
    d.w.run(0.4);
    d.w.tap("Pick date & time");
    d.w.run(0.3);
    let date = d.w.at(&text);
    d.w.click(date);
    d.w.key("ctrl+A");
    d.w.write("Mar 7, 2031");
    d.w.tap("Schedule send");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.waiting(), 1);
    assert!(d.w.said().starts_with("Send scheduled for Fri, Mar 7"), "{}", d.w.said());
    // the next one is offered the same time
    d.write_to("ron@x.com", "With it");
    d.w.write("Me too");
    d.w.run(0.2);
    d.w.click(menu);
    d.w.run(0.3);
    d.w.tap("Schedule send");
    d.w.run(0.4);
    d.w.shot("schedule-again");
    assert!(d.w.sees("Last scheduled time") && d.w.sees("Mar 7, 8:00 AM"), "{:?}", d.w.texts());
    d.w.tap("Last scheduled time");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.waiting(), 2);
    let l = &d.app().local.scheduled;
    assert!(l.iter().filter(|s| s.acct == me).all(|s| s.at == l.iter().find(|s| s.acct == me).unwrap().at));

    // both stopped at once
    d.go(Folder::Label(SCHEDULED.into()));
    d.check(&["In time", "With it"]);
    d.w.tap("Cancel send");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.waiting(), d.w.said()), (0, "Sending cancelled. The 2 messages are back in Drafts."));
    assert!(d.rows().is_empty() && d.app().composes.is_empty());
    d.go(Folder::Label(DRAFT.into()));
    assert_eq!(d.rows().len(), 2);
}

#[test]
fn scheduling_goes_wrong() {
    let mut d = desk("schedbad", |s| mails(s, 3), |_| {});
    // nobody to send it to
    d.w.press('c');
    d.w.run(0.5);
    d.w.key("Tab");
    d.w.write("Whom");
    d.w.key("Tab");
    d.w.write("Hm.");
    let send = d.w.find("Send").unwrap();
    d.w.click(pos2(send.right() + 32.0, send.center().y));
    d.w.run(0.3);
    d.w.tap("Schedule send");
    d.w.run(0.4);
    d.w.shot("schedule-nobody");
    assert!(d.w.sees("Please specify at least one recipient."), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(1.0);
    d.w.key("ctrl+shift+D");
    d.w.run(0.3);
    d.calm();

    // Gmail can't be reached: it's open again, with everything in it
    let notes = d.file("sched.txt", b"12345");
    d.write_to("ron@x.com", "Not today");
    d.w.write("The te");
    d.w.drop_files(vec![notes]);
    d.w.run(0.6);
    d.calm();
    d.g.now().offline = true;
    // (something Gmail doesn't have yet: a draft that's all there can be scheduled without a
    // connection)
    d.w.write("xt");
    d.schedule_in(86400);
    assert!(d.w.until(40.0, |a| !a.composes.is_empty() && a.popup.is_some()), "it doesn't come back");
    d.w.run(0.3);
    d.w.shot("schedule-failed");
    assert!(d.w.sees("Your message wasn't scheduled") && d.w.texts().iter().any(|t| t.contains("nothing is lost")), "{:?}", d.w.texts());
    d.w.key("Enter");
    d.w.run(0.5);
    assert_eq!((d.compose().body.as_str(), d.compose().files.len(), d.waiting()), ("The text", 1, 0));
    // the cursor is back in the text
    d.w.write(" and on");
    assert_eq!(d.compose().body, "The text and on");
    d.g.now().offline = false;
    d.schedule_in(86400);
    d.w.until_seen(40.0, "Undo");
    assert_eq!((d.waiting(), d.drafts().len(), d.app().composes.len()), (1, 1, 0));
    // taken back with the notification's "Undo"
    d.w.tap("Undo");
    d.w.run(0.5);
    d.calm();
    assert_eq!((d.waiting(), d.compose().body.as_str(), d.compose().files.len()), (0, "The text and on", 1));
    // and a third time: the same draft
    d.schedule_in(86400);
    d.calm();
    assert_eq!((d.waiting(), d.drafts().len()), (1, 1));
}

#[test]
fn templates() {
    let mut d = desk("templates", |s| mails(s, 3), |s| {
        let me = s.active.clone();
        s.signature.insert(me, "Dana, the team".into());
    });
    let names = |d: &Desk| d.app().local.templates.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
    crate::local::update(|l| l.templates.clear());
    d.w.run(1.0);
    d.write_to("ron@x.com", "Weekly report");
    d.w.write("Hi,\nhere it is.");
    d.w.key("ctrl+A");
    d.w.key("ctrl+B");
    d.templates_menu();
    assert!(d.w.sees("No saved templates") && !d.w.sees("Delete template"), "{:?}", d.w.texts());
    d.w.tap("Save draft as template");
    d.w.run(0.4);
    assert!(!d.w.sees("Overwrite template"));
    d.w.tap("Save as new template");
    d.w.run(0.4);
    d.w.shot("template-name");
    // Enter alone: it's called like the subject
    assert!(d.w.sees("Enter new template name"));
    d.w.key("Enter");
    d.w.run(0.3);
    assert_eq!((names(&d), d.w.toast().as_str()), (vec!["Weekly report".to_string()], "Template \"Weekly report\" saved."));
    // the message goes on; its signature isn't in the template
    assert_eq!(d.app().local.templates[0].body, "Hi,\nhere it is.");
    d.w.key("Escape");
    d.w.run(0.6);
    d.calm();
    // put into another one: with its subject and its looks, before the signature
    d.w.press('c');
    d.w.run(0.6);
    d.w.write("noa@x.com\n");
    d.templates_menu();
    d.w.shot("templates-menu");
    assert!(d.w.sees("Insert template"));
    d.w.tap("Weekly report");
    d.w.run(0.4);
    assert_eq!(d.compose().subject, "Weekly report");
    assert!(d.compose().body.starts_with("Hi,\nhere it is.") && d.compose().body.ends_with("Dana, the team"), "{:?}", d.compose().body);
    assert!(d.html().contains("<b>Hi,"), "{}", d.html());
    // with a subject of its own it keeps that
    d.w.key("Escape");
    d.w.run(0.6);
    d.write_to("lior@x.com", "Mine");
    d.w.write("Before. ");
    d.templates_menu();
    d.w.tap("Weekly report");
    d.w.run(0.4);
    assert_eq!((d.compose().subject.as_str(), d.compose().body.starts_with("Before. Hi,\nhere it is.")), ("Mine", true), "{:?}", d.compose().body);
    // written over: it asks first
    d.templates_menu();
    d.w.tap("Save draft as template");
    d.w.run(0.4);
    d.w.shot("templates-over");
    let over = d.w.seen().into_iter().filter(|t| t.0 == "Weekly report").map(|t| t.1.center()).max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    d.w.click(over);
    d.w.run(0.4);
    d.w.shot("template-overwrite");
    assert!(d.w.sees("Overwrite template") && d.w.texts().iter().any(|t| t.contains("This will overwrite the saved text for \"Weekly report\".")), "{:?}", d.w.texts());
    assert_eq!(d.app().local.templates[0].body, "Hi,\nhere it is.");
    d.w.tap("Save");
    d.w.run(0.3);
    assert_eq!((names(&d).len(), d.app().local.templates[0].body.as_str(), d.app().local.templates[0].subject.as_str()), (1, "Before. Hi,\nhere it is.", "Mine"));
    // one with a name of its own
    d.templates_menu();
    d.w.tap("Save draft as template");
    d.w.run(0.4);
    d.w.tap("Save as new template");
    d.w.run(0.4);
    d.w.write("תודה");
    d.w.tap("Save");
    d.w.run(0.3);
    assert_eq!(names(&d), ["Weekly report", "תודה"]);
    // deleted: it asks, too
    d.templates_menu();
    d.w.tap("Delete template");
    d.w.run(0.4);
    let gone = d.w.seen().into_iter().filter(|t| t.0 == "Weekly report").map(|t| t.1.center()).max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    d.w.click(gone);
    d.w.run(0.4);
    d.w.shot("template-delete");
    assert_eq!(names(&d).len(), 2);
    d.w.tap("Delete");
    d.w.run(0.3);
    assert_eq!((names(&d), d.w.toast().as_str()), (vec!["תודה".to_string()], "Template \"Weekly report\" deleted."));
    crate::local::update(|l| l.templates.clear());
}

/// A blocked sender's mail says so, and there are two ways back.
#[test]
fn blocked_and_back() {
    let mut d = desk("unblock", |s| mails(s, 4), |_| {});
    let me = d.me.clone();
    let blocked = |d: &Desk| d.app().local.blocked.iter().filter(|b| b.0 == me).map(|b| b.1.clone()).collect::<Vec<_>>();
    for k in [1, 2] {
        d.w.app.acts.push(Act::Block { acct: me.clone(), email: format!("P{k}@x.com"), on: true });
        d.w.run(0.2);
    }
    assert_eq!((blocked(&d), d.w.toast().as_str()), (vec!["p1@x.com".to_string(), "p2@x.com".into()], "You have blocked P2@x.com. New messages from them will go to Spam."));
    d.open("Subject 1");
    d.w.shot("blocked-mail");
    assert!(d.w.sees("You blocked p1@x.com. New messages from them go to Spam."), "{:?}", d.w.texts());
    d.w.tap("Unblock");
    d.w.run(0.3);
    assert_eq!((blocked(&d), d.w.toast().as_str()), (vec!["p2@x.com".to_string()], "You have unblocked p1@x.com."));
    assert!(!d.w.sees("You blocked p1@x.com. New messages from them go to Spam."));
    d.filters_page();
    d.w.shot("blocked-list");
    assert!(d.w.sees("p2@x.com") && !d.w.sees("You currently have no blocked addresses."));
    d.w.tap("unblock");
    d.w.run(0.3);
    assert!(blocked(&d).is_empty() && d.w.sees("You currently have no blocked addresses."));
}

/// Several at once, taken back from where they went.
#[test]
fn unsnoozed_and_unmuted() {
    let mut d = desk("severalback", |s| mails(s, 6), |_| {});
    d.go(Folder::Inbox);
    let ids: Vec<String> = ["Subject 1", "Subject 2", "Subject 3"].iter().map(|s| d.row(s).unwrap().id).collect();
    let until = chrono::Local::now().timestamp() + 86400;
    d.w.app.acts.push(Act::Snooze { ids: ids.clone(), until });
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows().len(), 3);
    d.go(Folder::Label(SNOOZED.into()));
    d.check(&["Subject 1", "Subject 3"]);
    d.w.tap("Unsnooze");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.w.said(), d.rows()), ("2 conversations unsnoozed.", vec!["Subject 2".to_string()]));
    assert_eq!((d.labels("Subject 1").as_str(), d.labels("Subject 3").as_str(), d.labels("Subject 2").as_str()), ("INBOX", "INBOX,UNREAD", ""));
    // in the open one, too
    d.open("Subject 2");
    assert!(d.w.texts().iter().any(|t| t.starts_with("Snoozed until ")), "{:?}", d.w.texts());
    d.w.shot("snoozed-open");
    d.w.tap("Unsnooze");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.labels("Subject 2"), "INBOX");
    // muted, and both back
    d.go(Folder::All);
    d.w.app.acts.push(Act::Mute(ids[..2].to_vec(), true));
    d.w.run(0.3);
    d.calm();
    d.check(&["Subject 1", "Subject 2"]);
    d.w.press('m');
    d.w.run(0.3);
    assert_eq!((d.w.toast().as_str(), d.app().muted(&ids[0]), d.app().muted(&ids[1])), ("2 conversations unmuted.", false, false));
    // [ and ] where there's nothing to take it out of: only on to the next one
    d.w.key("Escape");
    d.open("Subject 1");
    d.w.frame(vec![egui::Event::Text("]".into())]);
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.app().shown_now().map(|t| t.subject.clone()).as_deref(), Some("Subject 2"));
    assert_eq!(d.labels("Subject 1"), "", "(muted, it had left the inbox)");
}
