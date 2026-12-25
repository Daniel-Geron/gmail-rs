//! More of the whole app against the stand-in (see apptest.rs): searching.

use crate::app::Act;
use crate::apptest::{Desk, desk, mails};
use crate::apptest_menus::label;
use crate::fake::State;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{Pos2, pos2, vec2};

const DAY: i64 = 24 * 60;

fn mailbox(s: &mut State) {
    mails(s, 3);
    label(s, "Label_5", "Work/Big clients");
    label(s, "Label_6", "Biking");
    let me = s.me.clone();
    let m = s.mail_from("Ron Cohen <ron@x.com>", "Budget 2026", "the numbers", None, &["INBOX", "Label_5"], 60);
    s.mail_from(&format!("Dana Levi <{me}>"), "Re: Budget 2026", "looks good", Some(&m.thread), &["SENT"], 50);
    s.mail_with("Rona Adler <rona@y.com>", "Slides", &[("application/pdf", "deck.pdf", b"%PDF-1.4 nothing")], &["INBOX", "UNREAD"], 3 * DAY);
    s.mail_from("Ron Cohen <ron@x.com>", "Old plans", "from long ago", None, &["INBOX"], 400 * DAY);
    s.mail_from("Ron Cohen <ron@x.com>", "Thrown away", "not needed", None, &["TRASH"], 5 * DAY);
}

const BOX: Pos2 = pos2(500.0, 32.0);

impl Desk {
    fn type_in_box(&mut self, text: &str) {
        self.w.click(BOX);
        self.w.key("ctrl+A");
        self.w.write(text);
        self.w.run(0.2);
    }

    /// A button of the top bar.
    fn top(&self, ic: &str) -> Pos2 {
        self.w.seen().into_iter().find(|t| t.0 == ic && t.1.center().y < 56.0).unwrap_or_else(|| panic!("no such button: {:?}", self.w.texts())).1.center()
    }

    /// The box in the row of a form with this name.
    fn field(&mut self, name: &str) {
        let at = self.w.at(name);
        self.w.click(at + vec2(200.0, 0.0));
        self.w.run(0.1);
    }

    fn found(&self) -> Vec<String> {
        assert!(self.app().folder.searched().is_some(), "{:?}", self.app().folder);
        self.rows()
    }
}

#[test]
fn what_the_list_offers() {
    let mut d = desk("offers", mailbox, |_| {});
    d.w.click(BOX);
    d.w.run(0.2);
    assert!(["Has attachment", "Last 7 days", "From me"].iter().all(|t| d.w.sees(t)), "{:?}", d.w.texts());
    // conversations that are loaded: the first is picked and opened with the keyboard
    d.w.write("bud num");
    d.w.run(0.2);
    d.w.shot("find-talks");
    assert!(d.w.sees("Ron Cohen, me") && d.w.sees("All search results for \"bud num\"") && d.w.sees("Press ENTER"), "{:?}", d.w.texts());
    d.w.keys(&["ArrowDown", "Enter"]);
    assert!(d.w.until(10.0, |a| a.shown_now().is_some_and(|t| t.subject == "Budget 2026")));
    d.calm();
    assert_eq!((d.app().search.as_str(), &d.app().folder), ("", &Folder::All));
    d.w.key("Escape");
    d.w.press('u');
    // people, by the mouse
    d.type_in_box("ron");
    d.w.shot("find-people");
    d.w.tap("rona@y.com");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("from:rona@y.com", vec!["Slides".to_string()]));
    // Enter with nothing picked: what's typed
    d.type_in_box("numbers");
    d.w.key("Enter");
    d.calm();
    assert_eq!(d.found(), ["Budget 2026"]);
    // what was searched for before; and one of them taken off the list
    d.type_in_box("");
    d.w.key("Backspace");
    d.w.run(0.6);
    let row = d.w.find("from:rona@y.com").expect("it isn't remembered");
    d.w.hover(row.center());
    d.w.run(0.2);
    d.w.shot("find-recent");
    let close = d.w.seen().into_iter().find(|t| t.0 == icon::CLOSE && (t.1.center().y - row.center().y).abs() < 4.0).unwrap().1.center();
    d.w.click(close);
    d.w.run(0.3);
    assert!(!d.w.sees("from:rona@y.com") && d.w.sees("numbers") && !d.app().s.recent_searches.iter().any(|r| r.contains("rona")), "{:?}", d.w.texts());
    // the operators and what they can be given
    d.type_in_box("ron is:");
    assert!(["is:unread", "is:read", "is:starred", "is:muted"].iter().all(|t| d.w.sees(t)), "{:?}", d.w.texts());
    d.w.write("unr");
    d.w.run(0.1);
    assert!(!d.w.sees("is:starred"));
    d.w.shot("find-operators");
    d.w.keys(&["ArrowDown", "Enter"]);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("ron is:unread", vec!["Slides".to_string()]));
    // a label: that's the label itself, not a search
    d.type_in_box("label:bi");
    assert!(d.w.sees("Work/Big clients") && d.w.sees("Biking"));
    d.w.shot("find-labels");
    let rows: Vec<f32> = ["Biking", "Work/Big clients"].iter().map(|n| d.w.seen().into_iter().find(|t| t.0 == *n && t.1.left() > 256.0).unwrap().1.top()).collect();
    assert!(rows[0] < rows[1], "the one that begins with it first");
    let at = d.w.seen().into_iter().find(|t| t.0 == "Work/Big clients" && t.1.left() > 256.0).unwrap().1.center();
    d.w.click(at);
    d.w.run(0.2);
    d.calm();
    assert_eq!((&d.app().folder, d.app().search.as_str(), d.rows().len()), (&Folder::Label("Label_5".into()), "label:work-big-clients ", 1));
    // Esc: back to the mail
    d.type_in_box("x");
    d.w.key("Escape");
    d.w.run(0.2);
    assert!(!d.w.sees("Press ENTER"));
}

#[test]
fn a_folder_says_its_search() {
    let mut d = desk("boxtext", mailbox, |_| {});
    d.go(Folder::Label(SENT.into()));
    assert_eq!(d.app().search, "in:sent ");
    // written on
    d.w.press('/');
    d.w.run(0.2);
    d.w.write("budget");
    d.w.key("Enter");
    d.w.run(0.1);
    d.calm();
    assert_eq!((d.app().folder.clone(), d.rows()), (Folder::Search("in:sent budget".into()), vec!["Budget 2026".to_string()]));
    // the × takes one home
    let x = d.top(icon::CLOSE);
    d.w.click(x);
    d.w.run(0.2);
    d.calm();
    assert_eq!((&d.app().folder, d.app().search.as_str()), (&Folder::All, ""));
    // something typed and not searched for: it only empties the box
    d.type_in_box("abc");
    let x = d.top(icon::CLOSE);
    d.w.click(x);
    d.w.run(0.2);
    assert!(d.app().search.is_empty() && d.app().find.open && d.app().folder == Folder::All);
}

#[test]
fn search_options() {
    let mut d = desk("options", mailbox, |_| {});
    let tune = d.top(icon::TUNE);
    d.w.click(tune);
    d.w.run(0.3);
    assert!(["From", "To", "Subject", "Includes the words", "Doesn't have", "Size", "Date within", "Search", "Has attachment", "Create filter"].iter().all(|t| d.w.sees(t)), "{:?}", d.w.texts());
    d.w.shot("options");
    // the cursor is in the first box; people are suggested
    d.w.write("ron c");
    d.w.run(0.2);
    assert!(d.w.sees("ron@x.com"), "{:?}", d.w.texts());
    d.w.shot("options-people");
    d.w.keys(&["ArrowDown", "Enter"]);
    d.w.run(0.2);
    assert_eq!(d.app().find.options.as_ref().unwrap().c.from, "ron@x.com");
    d.field("Subject");
    d.w.write("budget");
    d.w.key("Enter");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("from:ron@x.com subject:budget", vec!["Budget 2026".to_string()]));
    assert!(d.app().find.options.is_none());
    // opened over a search, they say what it is
    d.w.click(tune);
    d.w.run(0.3);
    let o = d.app().find.options.clone().unwrap();
    assert_eq!((o.c.from.as_str(), o.c.subject.as_str(), o.c.words.as_str()), ("ron@x.com", "budget", ""));
    // somewhere else, and only what's new
    d.field("Subject");
    d.w.keys(&["ctrl+A", "Backspace"]);
    d.w.tap("All Mail");
    d.w.run(0.3);
    d.w.shot("options-places");
    d.w.tap("Mail & Spam & Trash");
    d.w.run(0.2);
    d.w.click(d.w.at("Date within") + vec2(400.0, 0.0));
    d.w.run(0.1);
    d.w.write("today");
    d.w.tap("1 day");
    d.w.run(0.2);
    d.w.tap("1 week");
    d.w.run(0.2);
    d.w.shot("options-filled");
    let search = d.w.seen().into_iter().filter(|t| t.0 == "Search").map(|t| t.1.center()).max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    d.g.now().log.clear();
    d.w.click(search);
    d.w.run(0.2);
    d.calm();
    assert!(d.app().search.starts_with("from:ron@x.com after:20") && d.app().search.ends_with(" in:anywhere"), "{}", d.app().search);
    assert_eq!(d.found(), ["Budget 2026", "Thrown away"]);
    // a size
    d.w.click(tune);
    d.w.run(0.3);
    assert_eq!(d.app().find.options.as_ref().unwrap().within, 2);
    d.w.key("Escape");
    d.w.run(0.2);
    assert!(d.app().find.options.is_none(), "Esc closes them");
    d.w.app.acts.push(Act::Go(Folder::All));
    d.w.run(0.2);
    d.calm();
    d.w.click(tune);
    d.w.run(0.3);
    let size = d.w.at("Size");
    d.w.click(size + vec2(360.0, 0.0));
    d.w.write("1");
    d.w.tap("MB");
    d.w.run(0.2);
    d.w.tap("KB");
    d.w.run(0.2);
    d.w.tap("greater than");
    d.w.run(0.2);
    d.w.tap("less than");
    d.w.run(0.2);
    d.w.tap("Has attachment");
    d.w.run(0.2);
    // a click beside them closes them, and nothing else
    d.w.shot("options-size");
    let o = d.app().find.options.clone().unwrap();
    assert_eq!(o.query(), "has:attachment smaller:1K");
    d.w.tap("Create filter");
    d.w.run(0.3);
    assert!(d.w.sees("When a message is an exact match for your search criteria:") && d.w.sees("has:attachment smaller:1K"), "{:?}", d.w.texts());
    d.w.tap("Cancel");
    d.w.run(0.3);
    d.w.click(tune);
    d.w.run(0.3);
    let folder = d.app().folder.clone();
    d.w.click(pos2(700.0, 700.0));
    d.w.run(0.3);
    assert!(d.app().find.options.is_none() && d.app().folder == folder);
    // the icon closes them as well
    d.w.click(tune);
    d.w.run(0.2);
    d.w.click(tune);
    d.w.run(0.2);
    assert!(d.app().find.options.is_none());
}

#[test]
fn chips_over_the_results() {
    let mut d = desk("chips", mailbox, |_| {});
    d.w.app.acts.push(Act::Search("ron".into()));
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.found(), ["Budget 2026", "Slides", "Old plans"]);
    d.w.shot("chips");
    // whose
    d.w.tap("From");
    d.w.run(0.3);
    d.w.shot("chips-from");
    assert!(d.w.sees("rona@y.com") && d.w.sees("ron@x.com"), "{:?}", d.w.texts());
    d.w.write("cohen");
    d.w.run(0.2);
    assert!(!d.w.sees("rona@y.com"));
    d.w.tap("ron@x.com");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("ron from:ron@x.com", vec!["Budget 2026".to_string(), "Old plans".into()]));
    // when
    d.w.tap("Any time");
    d.w.run(0.3);
    d.w.shot("chips-time");
    d.w.tap("Older than a year");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("ron from:ron@x.com older_than:1y", vec!["Old plans".to_string()]));
    d.w.tap("Older than a year");
    d.w.run(0.3);
    d.w.tap("Custom range…");
    d.w.run(0.3);
    let today = chrono::Local::now().date_naive();
    let day = |ago: u64| (today - chrono::Days::new(ago)).format("%Y/%-m/%-d").to_string();
    let first = d.w.seen().into_iter().filter(|t| t.0 == "From" && t.1.left() > 256.0).map(|t| t.1.center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    d.w.click(first + vec2(120.0, 0.0));
    d.w.write(&day(4));
    d.w.click(first + vec2(120.0, 36.0));
    d.w.write(&day(0));
    d.w.run(0.2);
    d.w.shot("chips-range");
    d.g.now().log.clear();
    d.w.tap("Apply");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.clone(), d.found()), (format!("ron from:ron@x.com after:{} before:{}", day(4), (today + chrono::Days::new(1)).format("%Y/%-m/%-d")), vec!["Budget 2026".to_string()]));
    let since = today.checked_sub_days(chrono::Days::new(4)).unwrap().and_hms_opt(0, 0, 0).unwrap().and_local_timezone(chrono::Local).earliest().unwrap().timestamp();
    assert!(d.g.now().log.iter().any(|l| l.contains(&format!("after%3A{since}"))), "days are given as seconds: {:?}", d.g.now().log);
    // off again, with what's in the menus
    let chip = d.w.seen().into_iter().find(|t| t.0.contains(" – ") && t.1.center().y > 100.0 && t.1.center().y < 160.0).unwrap().1.center();
    d.w.click(chip);
    d.w.run(0.3);
    d.w.tap("Any time");
    d.w.run(0.2);
    d.calm();
    d.w.tap("From Ron Cohen");
    d.w.run(0.3);
    d.w.tap("Anyone");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found().len()), ("ron", 3));
    // with files
    d.w.tap("Has attachment");
    d.w.run(0.3);
    d.w.shot("chips-files");
    d.w.tap("PDFs");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("ron filename:pdf", vec!["Slides".to_string()]));
    d.w.tap("PDFs");
    d.w.run(0.3);
    d.w.tap("With or without");
    d.w.run(0.2);
    d.calm();
    // unread, on and off
    d.w.tap("Is unread");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.app().search.as_str(), d.found()), ("ron is:unread", vec!["Slides".to_string()]));
    d.w.tap("Is unread");
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.app().search, "ron");
    // the rest is in the options
    d.w.tap("Advanced search");
    d.w.run(0.3);
    assert_eq!(d.app().find.options.as_ref().map(|o| o.c.words.clone()).as_deref(), Some("ron"));
    d.w.key("Escape");
    d.w.run(0.2);
    // nothing found: the options are offered
    d.w.app.acts.push(Act::Search("nosuchthing".into()));
    d.w.run(0.2);
    d.calm();
    d.w.shot("found-nothing");
    d.w.tap("Search options");
    d.w.run(0.3);
    assert_eq!(d.app().find.options.as_ref().map(|o| o.c.words.clone()).as_deref(), Some("nosuchthing"));
}

/// The mouse's side buttons and Alt with an arrow: through everything that was looked at, as in a
/// browser.
#[test]
fn back_and_forward() {
    let mut d = desk("travel", |s| { mails(s, 35); mailbox(s) }, |s| s.page_size = 10);
    let side = |d: &mut Desk, forward: bool| {
        let button = if forward { egui::PointerButton::Extra2 } else { egui::PointerButton::Extra1 };
        d.w.frame(vec![egui::Event::PointerButton { pos: pos2(700.0, 400.0), button, pressed: true, modifiers: Default::default() }]);
        d.w.frame(vec![egui::Event::PointerButton { pos: pos2(700.0, 400.0), button, pressed: false, modifiers: Default::default() }]);
        d.w.run(0.2);
        d.calm();
    };
    // nowhere to go yet
    side(&mut d, false);
    side(&mut d, true);
    assert_eq!((&d.app().folder, d.app().open.is_none()), (&Folder::All, true));
    // the third page, a conversation there, Sent, a search, the settings
    for _ in 0..2 {
        d.w.app.acts.push(Act::Page(1));
        d.w.run(0.1);
        d.calm();
    }
    let third = d.rows();
    d.w.tap(&third[4]);
    d.w.run(0.2);
    d.calm();
    let open = d.app().open.clone().unwrap();
    d.go(Folder::Label(SENT.into()));
    d.type_in_box("ron");
    d.w.key("Enter");
    d.w.run(0.1);
    d.calm();
    let found = d.rows();
    d.w.app.acts.push(Act::Settings);
    d.w.run(0.2);
    d.calm();
    // back through all of it, with the mouse and with the keyboard
    side(&mut d, false);
    assert_eq!((d.app().page == crate::app::Page::Mail, d.app().search.as_str(), d.rows()), (true, "ron", found));
    d.w.key("alt+ArrowLeft");
    d.w.run(0.1);
    d.calm();
    assert_eq!((&d.app().folder, d.app().search.as_str()), (&Folder::Label(SENT.into()), "in:sent "));
    side(&mut d, false);
    assert_eq!((&d.app().folder, d.app().open.as_ref(), d.app().search.as_str()), (&Folder::All, Some(&open), ""));
    assert!(d.app().shown_now().is_some());
    side(&mut d, false);
    assert_eq!((d.app().open.is_none(), d.rows()), (true, third.clone()));
    side(&mut d, false);
    assert_eq!(d.app().list().unwrap().page, 1);
    side(&mut d, false);
    assert_eq!((d.app().list().unwrap().page, d.rows().len()), (0, 10));
    side(&mut d, false);
    assert_eq!((d.app().list().unwrap().page, &d.app().folder), (0, &Folder::All));
    // and forward again
    d.w.key("alt+ArrowRight");
    d.w.run(0.1);
    d.calm();
    side(&mut d, true);
    assert_eq!((d.app().list().unwrap().page, d.rows()), (2, third.clone()));
    side(&mut d, true);
    assert_eq!(d.app().open.as_ref(), Some(&open));
    // going somewhere else from here: there's no forward any more
    d.go(Folder::Label(STARRED.into()));
    side(&mut d, true);
    assert_eq!(d.app().folder, Folder::Label(STARRED.into()));
    side(&mut d, false);
    assert_eq!((&d.app().folder, d.app().open.as_ref()), (&Folder::All, Some(&open)));
    // with a question on the screen it only closes that
    d.w.app.popup = Some(crate::app::Popup::Error { title: "Title".into(), text: "Text".into() });
    d.w.run(0.2);
    side(&mut d, false);
    assert!(d.app().popup.is_none() && d.app().open.as_ref() == Some(&open));
}
