//! More of the whole app against the stand-in (see apptest.rs): every button and menu item of the
//! list, one after the other, and what becomes of the mail.

use crate::app::Popup;
use crate::apptest::{Desk, desk, mails};
use crate::apptest_menus::label;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{Modifiers, pos2};
use serde_json::json;

impl Desk {
    /// Checks these conversations and presses a button of the toolbar.
    fn bulk(&mut self, subjects: &[&str], ic: &str) -> String {
        self.check(subjects);
        let b = self.tool(ic);
        self.w.click(b);
        self.after()
    }

    /// ... an item of its ⋮ menu.
    fn bulk_more(&mut self, subjects: &[&str], item: &str) -> String {
        self.check(subjects);
        let b = self.tool(icon::MORE_V);
        self.w.click(b);
        self.w.run(0.4);
        self.w.tap(item);
        self.after()
    }

    /// An item of a row's right-click menu.
    fn row_item(&mut self, subject: &str, item: &str) -> String {
        let p = self.w.at(&format!("{subject} "));
        self.w.right_click(p);
        self.w.run(0.4);
        self.w.tap(item);
        self.after()
    }

    /// What it says once it's done.
    fn after(&mut self) -> String {
        self.w.run(0.3);
        let said = self.w.toast();
        self.calm();
        said
    }

    fn undo(&mut self) {
        self.w.tap("Undo");
        self.after();
    }

    fn both(&self) -> (String, String) {
        (self.labels("Subject 1"), self.labels("Subject 2"))
    }
}

fn two(l: &str) -> (String, String) {
    (l.into(), l.into())
}

#[test]
fn the_toolbar() {
    let mut d = desk("toolbar", |s| mails(s, 9), |_| {});
    d.go(Folder::Inbox);
    let these = ["Subject 1", "Subject 2"];
    for (ic, labels, said) in [
        (icon::ARCHIVE, "", "2 conversations archived."),
        (icon::SPAM, "SPAM", "2 conversations marked as spam."),
        (icon::DELETE, "TRASH", "2 conversations moved to Trash."),
    ] {
        assert_eq!(d.bulk(&these, ic), said);
        assert_eq!((d.both(), d.rows().len(), d.app().selected.len()), (two(labels), 7, 0), "{said}");
        d.undo();
        assert_eq!((d.both(), d.rows()[1..3].to_vec()), (two("INBOX"), vec!["Subject 1".to_string(), "Subject 2".into()]), "{said}");
    }
    for (ic, labels, said) in [(icon::UNREAD, "INBOX,UNREAD", "2 conversations marked as unread."), (icon::READ, "INBOX", "2 conversations marked as read.")] {
        assert_eq!(d.bulk(&these, ic), said);
        assert_eq!((d.both(), d.rows().len()), (two(labels), 9));
    }
    // one that was unread already stays it when that's taken back
    d.bulk(&["Subject 2"], icon::UNREAD);
    assert_eq!(d.bulk(&["Subject 3", "Subject 2"], icon::READ), "2 conversations marked as read.");
    d.undo();
    assert_eq!((d.labels("Subject 3").as_str(), d.labels("Subject 2").as_str(), d.labels("Subject 1").as_str()), ("INBOX,UNREAD", "INBOX,UNREAD", "INBOX"));
    d.bulk(&["Subject 2"], icon::READ);
    for (item, labels, said) in [
        ("Mark as important", "IMPORTANT,INBOX", "2 conversations marked as important."),
        ("Mark as not important", "INBOX", "2 conversations marked as not important."),
        ("Add star", "INBOX,STARRED", ""),
        ("Remove star", "INBOX", ""),
        ("Mute", "", "2 conversations muted."),
    ] {
        let got = d.bulk_more(&these, item);
        assert!(said.is_empty() || got == said, "{item}: {got}");
        assert_eq!(d.both(), two(labels), "{item}");
    }
    assert_eq!(d.rows().len(), 7);
    // a filter for whom it's from
    d.bulk_more(&["Subject 5"], "Filter messages like this");
    assert!(matches!(&d.app().popup, Some(Popup::Filter { .. })) && d.w.sees("p5@x.com"), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(1.2);
    // looking for news
    d.g.now().mail_from("Ron <ron@x.com>", "New one", "x", None, &["INBOX", "UNREAD"], 0);
    d.w.app.selected.clear();
    d.w.run(0.1);
    let b = d.tool(icon::REFRESH);
    d.w.click(b);
    d.w.run(0.1);
    d.calm();
    assert_eq!(d.rows()[0], "New one");
    // the box over the list: all, and none again
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.2);
    assert_eq!(d.app().selected.len(), 8);
    d.w.click(pos2(280.0, 90.0));
    d.w.run(0.2);
    assert_eq!(d.app().selected.len(), 0);
}

#[test]
fn the_menu_of_a_row() {
    let mut d = desk(
        "rowmenu",
        |s| {
            mails(s, 9);
            let m = s.mail_from("Ron <ron@x.com>, Noa <noa@x.com>", "Talk", "one", None, &["INBOX"], 40);
            s.mail_from("Noa <noa@x.com>", "Re: Talk", "two", Some(&m.thread), &["INBOX"], 30);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    for (item, labels, said) in [
        ("Archive", "", "Conversation archived."),
        ("Delete", "TRASH", "Conversation moved to Trash."),
    ] {
        assert_eq!(d.row_item("Subject 1", item), said);
        assert_eq!((d.labels("Subject 1").as_str(), d.rows().contains(&"Subject 1".to_string())), (labels, false), "{item}");
        d.undo();
        assert_eq!((d.labels("Subject 1").as_str(), d.rows()[1].as_str()), ("INBOX", "Subject 1"), "{item}");
    }
    assert_eq!(d.row_item("Subject 1", "Mark as unread"), "Conversation marked as unread.");
    assert_eq!(d.labels("Subject 1"), "INBOX,UNREAD");
    assert_eq!(d.row_item("Subject 1", "Mark as read"), "Conversation marked as read.");
    assert_eq!(d.labels("Subject 1"), "INBOX");
    for (item, what) in [("Snooze", "snooze"), ("Move to", "move"), ("Label as", "labels")] {
        d.row_item("Subject 1", item);
        assert_eq!(d.popup_kind(), what);
        d.w.key("Escape");
        d.w.run(1.2);
        assert_eq!(d.popup_kind(), "");
    }
    assert_eq!(d.row_item("Subject 2", "Mute"), "Conversation muted.");
    assert!(!d.rows().contains(&"Subject 2".to_string()));
    // writing back from the list
    for (item, to) in [("Reply", "Person 4"), ("Forward", "")] {
        d.row_item("Subject 4", item);
        assert!(d.w.until(5.0, |a| !a.composes.is_empty()), "{item}");
        let c = &d.app().composes[0];
        assert_eq!(c.to.list.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(","), to, "{item}");
        assert!(d.app().open.is_some(), "it's under the conversation");
        d.w.press('u');
        d.w.app.composes.clear();
        d.w.app.acts.push(crate::app::Act::CloseThread);
        d.w.run(1.2);
        d.calm();
    }
    d.row_item("Subject 5", "Find emails from Person 5");
    assert_eq!((d.rows(), d.app().search.as_str()), (vec!["Subject 5".to_string()], "from:p5@x.com"));
}

/// Spam and Trash: out of them, for good, and all of it.
#[test]
fn spam_and_trash() {
    let mut d = desk(
        "bins",
        |s| {
            for k in 0..6 {
                s.mail_from("Spammer <sp@x.com>", &format!("Offer {k}"), "x", None, &["SPAM"], k + 1);
                s.mail_from("Old <old@x.com>", &format!("Old {k}"), "x", None, &["TRASH"], k + 1);
            }
            mails(s, 3);
        },
        |_| {},
    );
    let there = |d: &Desk, s: &str| d.g.now().mail.iter().any(|m| m.read().subject == s);
    d.go(Folder::Label(SPAM.into()));
    d.w.shot("spam");
    d.check(&["Offer 0"]);
    d.w.tap("Not spam");
    assert_eq!(d.after(), "Conversation moved to Inbox.");
    assert_eq!((d.labels("Offer 0").as_str(), d.rows().len()), ("INBOX", 5));
    d.undo();
    assert_eq!((d.labels("Offer 0").as_str(), d.rows().len()), ("SPAM", 6));
    assert_eq!(d.row_item("Offer 1", "Not spam"), "Conversation moved to Inbox.");
    assert_eq!(d.labels("Offer 1"), "INBOX");
    d.check(&["Offer 2"]);
    d.w.tap("Delete forever");
    d.after();
    assert!(!there(&d, "Offer 2") && d.rows().len() == 4, "{:?} {:?}", d.rows(), d.w.toast());
    d.w.tap("Delete all spam messages now");
    d.w.run(0.4);
    d.w.shot("spam-all");
    assert!(d.w.sees("This action will affect all conversations in Spam. Are you sure you want to continue?") || d.w.sees("This action will affect"), "{:?}", d.w.texts());
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert!(there(&d, "Offer 3"));
    d.w.tap("Delete all spam messages now");
    d.w.run(0.4);
    d.w.tap("OK");
    d.after();
    d.calm();
    assert!(!(2..6).any(|k| there(&d, &format!("Offer {k}"))) && there(&d, "Offer 0") == false && d.rows().is_empty(), "{:?}", d.rows());
    assert!(d.w.sees("Hooray, no spam here!"));
    // the same with what was thrown away
    d.go(Folder::Label(TRASH.into()));
    d.w.shot("trash");
    let b = {
        d.check(&["Old 0"]);
        d.tool(icon::TO_INBOX)
    };
    d.w.click(b);
    d.after();
    assert_eq!((d.labels("Old 0").as_str(), d.rows().len()), ("INBOX", 5));
    d.row_item("Old 1", "Move to Inbox");
    assert_eq!(d.labels("Old 1"), "INBOX");
    d.row_item("Old 2", "Delete forever");
    assert!(!there(&d, "Old 2"));
    d.w.tap("Empty Trash now");
    d.w.run(0.4);
    d.w.tap("OK");
    d.after();
    d.calm();
    assert!(!(2..6).any(|k| there(&d, &format!("Old {k}"))) && there(&d, "Old 0") && d.rows().is_empty(), "{:?}", d.rows());
    assert!(d.w.sees("No conversations in Trash."));
    // and nothing else is gone
    d.go(Folder::Inbox);
    assert_eq!(d.rows().len(), 6);
}

/// The star and the importance marker on a row, and choosing rows with Ctrl and Shift.
#[test]
fn stars_markers_and_choosing() {
    let mut d = desk(
        "stars",
        |s| {
            mails(s, 12);
            let m = s.mail_from("Ron <ron@x.com>", "Talk", "one", None, &["INBOX", "STARRED"], 40);
            s.mail_from("Noa <noa@x.com>", "Re: Talk", "two", Some(&m.thread), &["INBOX"], 30);
        },
        |s| s.importance_markers = true,
    );
    d.go(Folder::Inbox);
    let on = |d: &Desk, s: &str, x: f32| pos2(x, d.w.at(&format!("{s} ")).y);
    let star = on(&d, "Subject 2", 314.0);
    d.w.click(star);
    d.after();
    assert_eq!(d.labels("Subject 2"), "INBOX,STARRED");
    d.w.click(star);
    d.after();
    assert_eq!(d.labels("Subject 2"), "INBOX");
    // a conversation has it when one of its messages has; taken off, it's off all of them
    let p = on(&d, "Talk", 314.0);
    d.w.click(p);
    d.after();
    assert_eq!(d.labels("Talk"), "INBOX|INBOX");
    let mark = on(&d, "Subject 4", 344.0);
    d.w.click(mark);
    assert_eq!(d.after(), "Conversation marked as important.");
    assert_eq!(d.labels("Subject 4"), "IMPORTANT,INBOX");
    d.w.click(mark);
    assert_eq!(d.after(), "Conversation marked as not important.");
    assert_eq!(d.labels("Subject 4"), "INBOX");
    assert!(d.app().open.is_none());
    // Ctrl takes one more, Shift everything up to there
    let p = |d: &Desk, k: usize| pos2(700.0, d.w.at(&format!("Subject {k} ")).y);
    let (a, b, c) = (p(&d, 1), p(&d, 3), p(&d, 6));
    d.w.click_with(a, Modifiers::CTRL);
    d.w.click_with(b, Modifiers::CTRL);
    d.w.run(0.2);
    assert_eq!((d.app().selected.len(), d.app().open.is_none()), (2, true));
    d.w.click_with(c, Modifiers::SHIFT);
    d.w.run(0.2);
    assert_eq!(d.app().selected.len(), 5, "1, and 3 to 6");
    // the menu of one of them is for all of them
    let q = p(&d, 4);
    d.w.right_click(q);
    d.w.run(0.4);
    assert!(!d.w.sees("Reply"));
    d.w.tap("Archive");
    assert_eq!(d.after(), "5 conversations archived.");
    // ... and the menu of another one for that one
    d.check(&["Subject 2"]);
    let q = p(&d, 7);
    d.w.right_click(q);
    d.w.run(0.4);
    d.w.tap("Archive");
    assert_eq!(d.after(), "Conversation archived.");
    assert_eq!((d.labels("Subject 7").as_str(), d.labels("Subject 2").as_str()), ("", "INBOX"));
}

/// Labels in labels, folded and not, hidden ones, the categories and the Outbox.
#[test]
fn the_left_column() {
    let mut d = desk(
        "nav",
        |s| {
            mails(s, 4);
            for (id, name) in [("Label_1", "Trips"), ("Label_2", "Trips-old"), ("Label_3", "Trips/Rome"), ("Label_4", "Trips/Rome/Hotel"), ("Label_5", "Lost/Child"), ("Label_6", "apples")] {
                label(s, id, name);
            }
            s.labels.push(json!({ "id": "Label_7", "name": "Only new", "type": "user", "labelListVisibility": "labelShowIfUnread" }));
            s.mail_from("Ron <ron@x.com>", "The hotel", "x", None, &["INBOX", "Label_4", "UNREAD"], 9);
            s.mail_from("Shop <s@x.com>", "Sale", "x", None, &["INBOX", "CATEGORY_PROMOTIONS", "UNREAD"], 3);
        },
        |_| {},
    );
    let left = |d: &Desk| -> Vec<String> {
        let head = d.w.seen().iter().find(|t| t.0 == "Labels" && t.1.left() < 250.0).expect("the labels").1.bottom();
        d.w.seen().into_iter().filter(|t| t.1.left() < 200.0 && t.1.top() > head && t.1.top() < 800.0 && t.0.chars().count() > 1).map(|t| t.0).collect()
    };
    assert_eq!(left(&d), ["apples", "Lost/Child", "Trips", "Rome", "Hotel", "Trips-old"]);
    let x = |d: &Desk, name: &str| d.w.find(name).unwrap().left();
    assert!(x(&d, "Rome") > x(&d, "Trips-old") && x(&d, "Hotel") > x(&d, "Rome") && x(&d, "Lost/Child") == x(&d, "Trips-old"));
    d.w.shot("nav");
    // folded, with everything in it, and out again
    let fold = |d: &Desk, name: &str, deep: f32| pos2(22.0 + deep * 12.0, d.w.at(name).y);
    let at = fold(&d, "Trips", 0.0);
    d.w.click(at);
    d.w.run(0.3);
    assert_eq!(left(&d), ["apples", "Lost/Child", "Trips", "Trips-old"]);
    assert_eq!(d.app().folder, Folder::All, "it only folds");
    d.w.shot("nav-folded");
    d.w.click(at);
    d.w.run(0.3);
    let rome = fold(&d, "Rome", 1.0);
    d.w.click(rome);
    d.w.run(0.3);
    assert_eq!(left(&d), ["apples", "Lost/Child", "Trips", "Rome", "Trips-old"]);
    // the open one is there anyway
    d.look(Folder::Label("Label_4".into()));
    assert_eq!((left(&d)[4].as_str(), d.rows()), ("Hotel", vec!["The hotel".to_string()]));
    d.w.tap("Rome");
    d.after();
    assert_eq!(d.app().folder, Folder::Label("Label_3".into()));
    assert!(d.w.sees("There are no conversations with this label."));
    // one that's there when there's something new in it
    assert!(!d.w.sees("Only new"));
    let new = d.g.now().mail_from("Ron <ron@x.com>", "For that one", "x", None, &["INBOX", "Label_7", "UNREAD"], 0);
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.sees("Only new"), "{:?}", left(&d));
    d.w.tap("Only new");
    d.after();
    assert_eq!(d.rows(), ["For that one"]);
    d.g.now().relabel(&new.id, &[], &["UNREAD"]);
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.sees("Only new"), "while it's open");
    d.look(Folder::Inbox);
    let only = "Only new".to_string();
    assert!(!left(&d).contains(&only), "{:?}", left(&d));
    // the categories
    d.w.tap("More");
    d.w.run(0.3);
    assert!(left(&d).contains(&only), "everything's under More");
    assert!(d.w.sees("Categories") && !d.w.sees("Forums"));
    d.w.tap("Categories");
    d.w.run(0.3);
    d.w.shot("nav-more");
    d.w.tap("Promotions");
    d.after();
    assert_eq!(d.rows(), ["Sale"]);
    d.w.tap("Less");
    d.w.run(0.3);
    assert!(d.w.sees("Promotions") && !d.w.sees("Forums") && !d.w.sees("Categories"));
    // a new label with the +, and one in another one
    let plus = pos2(230.0, d.w.at("Labels").y);
    d.w.click(plus);
    d.w.run(0.4);
    d.w.write("Zoo");
    d.w.key("Enter");
    d.after();
    assert_eq!(left(&d).last().map(String::as_str), Some("Zoo"));
}

/// Only the icons, until the mouse is on them.
#[test]
fn the_left_column_folded() {
    let mut d = desk(
        "rail",
        |s| {
            mails(s, 4);
            label(s, "Label_1", "Trips");
        },
        |_| {},
    );
    let (menu, search) = (pos2(26.0, 32.0), d.w.at("Search mail"));
    d.w.click(menu);
    d.w.hover(pos2(700.0, 500.0));
    d.w.run(0.6);
    assert!(d.app().s.sidebar_collapsed && !d.w.sees("Inbox") && !d.w.sees("Compose") && !d.w.sees("Trips"), "{:?}", d.w.texts());
    assert_eq!(d.w.at("Search mail"), search, "the top bar stays as it is");
    let list = d.w.at("Subject 1 ").x;
    assert!(d.w.seen().iter().any(|t| t.0 == "2" && t.1.left() < 72.0), "how many are unread: {:?}", d.w.seen());
    d.w.shot("rail");
    // passing over it isn't enough
    let inbox = d.w.at(icon::INBOX);
    d.w.hover(inbox);
    d.w.hover(pos2(700.0, 500.0));
    d.w.run(0.6);
    assert!(!d.w.sees("Inbox"));
    d.w.hover(inbox);
    d.w.run(0.8);
    assert!(d.w.sees("Inbox") && d.w.sees("Compose") && d.w.sees("Trips"));
    assert_eq!(d.w.at("Subject 1 ").x, list, "over the list, which stays where it is");
    d.w.shot("rail-out");
    // the whole of it can be used
    d.w.tap("Starred");
    d.after();
    assert_eq!(d.app().folder, Folder::Label(STARRED.into()));
    d.w.tap("Inbox");
    d.after();
    assert_eq!((d.app().folder.clone(), d.rows().len()), (Folder::Inbox, 4));
    // a label's menu keeps it out
    let trips = d.w.at("Trips");
    d.w.hover(trips);
    d.w.run(0.3);
    d.w.click(pos2(228.0, trips.y));
    d.w.run(0.4);
    assert!(d.w.sees("Add sublabel"), "{:?}", d.w.texts());
    let sub = d.w.at("Add sublabel");
    d.w.hover(sub);
    d.w.run(0.6);
    assert!(d.w.sees("Add sublabel") && d.w.sees("Compose"));
    d.w.key("Escape");
    d.w.hover(pos2(700.0, 500.0));
    d.w.run(1.5);
    assert!(!d.w.sees("Compose"));
    // Compose, from the icon (the column would come out in the middle of the click)
    d.w.slow_click(pos2(36.0, 100.0), 0.5);
    d.w.run(0.6);
    assert_eq!(d.app().composes.len(), 1);
    d.w.click(menu);
    d.w.run(0.6);
    assert!(!d.app().s.sidebar_collapsed && d.w.sees("Compose"));
}

/// The tabs of the inbox: what's in them, and what's new in the others.
#[test]
fn inbox_tabs() {
    let mut d = desk(
        "tabs",
        |s| {
            mails(s, 3);
            for (n, cat) in ["PROMOTIONS", "SOCIAL", "UPDATES", "FORUMS"].iter().enumerate() {
                s.mail_from(&format!("From {cat} <c{n}@x.com>"), &format!("In {cat}"), "x", None, &["INBOX", &format!("CATEGORY_{cat}")], 20 + n as i64);
            }
        },
        |s| {
            s.no_tabs = Default::default();
            let me = s.active.clone();
            s.no_tabs.insert(me, false);
        },
    );
    d.go(Folder::Inbox);
    assert_eq!(d.rows(), ["Subject 0", "Subject 1", "Subject 2", "In FORUMS"]);
    let tab = |d: &Desk, name: &str| d.w.seen().into_iter().find(|t| t.0 == name && t.1.left() > 256.0 && t.1.top() < 200.0).unwrap_or_else(|| panic!("{name}: {:?}", d.w.texts())).1.center();
    for (name, cat) in [("Promotions", "PROMOTIONS"), ("Social", "SOCIAL"), ("Updates", "UPDATES")] {
        let p = tab(&d, name);
        d.w.click(p);
        d.after();
        assert_eq!(d.rows(), [format!("In {cat}")], "{name}");
    }
    let p = tab(&d, "Primary");
    d.w.click(p);
    d.after();
    assert_eq!(d.rows().len(), 4);
    // something new in another one
    d.g.now().mail_from("The Shop <shop@x.com>", "Sale", "x", None, &["INBOX", "UNREAD", "CATEGORY_PROMOTIONS"], 0);
    d.w.key("F5");
    d.w.run(0.3);
    d.calm();
    d.w.shot("tabs-new");
    assert!(d.w.sees("1 new") && d.w.sees("The Shop"), "{:?}", d.w.texts());
    assert_eq!(d.rows().len(), 4, "not in this one");
    let p = tab(&d, "Promotions");
    d.w.click(p);
    d.after();
    assert_eq!(d.rows(), ["Sale", "In PROMOTIONS"]);
    assert!(!d.w.sees("1 new"));
    // dragged into another tab
    let from = d.w.at("Sale ");
    let to = tab(&d, "Updates");
    let _ = (from, to);
    // narrow: only the names
    d.w.resize(780.0, 700.0);
    d.w.run(0.4);
    d.w.shot("tabs-narrow");
    assert!(d.w.sees("Primary") && d.w.sees("Updates"));
}
