//! More of the whole app against the stand-in (see apptest.rs): what Gmail does without the
//! mouse. (Its list: support.google.com/mail/answer/6594.)

use crate::app::Page;
use crate::apptest::{Desk, desk, mails, two_accounts};
use crate::mail::Folder;
use crate::model::*;
use egui::Id;

impl Desk {
    fn focus(&self) -> Option<Id> {
        self.w.ctx.memory(|m| m.focused())
    }

    fn menu_open(&self) -> bool {
        egui::Popup::is_any_open(&self.w.ctx)
    }
}

#[test]
fn the_toolbar_and_its_menu() {
    let mut d = desk("keytools", |s| mails(s, 6), |_| {});
    d.go(Folder::Inbox);
    d.w.app.cursor = Some(2);
    // "," goes to the toolbar: the checkbox, its menu, "Refresh"…
    d.sign(",");
    assert!(d.focus().is_some());
    d.w.shot("tool-focus");
    d.w.key("Enter");
    d.w.run(0.2);
    assert_eq!((d.app().selected.len(), d.app().open.is_none()), (6, true), "Enter presses the button, and nothing else");
    d.w.key("ArrowRight");
    d.w.key("Enter");
    d.w.run(0.4);
    assert!(d.menu_open() && d.w.sees("Unstarred"), "{:?}", d.w.texts());
    d.w.keys(&["ArrowDown", "ArrowDown"]);
    d.w.run(0.1);
    d.w.shot("select-menu-keys");
    d.w.key("Enter");
    d.w.run(0.4);
    assert_eq!((d.app().selected.len(), d.menu_open()), (0, false), "\"None\"");
    d.w.key("Escape");
    // "." opens the menu of the toolbar: for what's checked
    d.w.app.cursor = Some(1);
    d.w.press('x');
    d.sign(".");
    d.w.run(0.3);
    assert!(d.menu_open() && d.w.sees("Mark as important"), "{:?}", d.w.texts());
    d.w.key("ArrowDown");
    d.w.run(0.1);
    d.w.shot("more-menu-keys");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.menu_open()), ("IMPORTANT,INBOX", false));
    // ... or for the open conversation
    d.w.key("Escape");
    d.open("Subject 4");
    d.sign(".");
    assert!(d.menu_open() && d.w.sees("Print all"), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(0.3);
    assert!(!d.menu_open() && d.app().open.is_some(), "Esc closes the menu, not the conversation");
    // its toolbar begins with the way back
    d.sign(",");
    d.w.key("Enter");
    d.w.run(0.3);
    assert!(d.app().open.is_none());
    // on the settings page there is none
    d.w.app.acts.push(crate::app::Act::Settings);
    d.w.run(0.5);
    d.sign(".");
    assert!(d.app().page == Page::Settings && !d.menu_open());
}

#[test]
fn snoozed_by_keyboard() {
    let mut d = desk("keysnooze", |s| mails(s, 4), |_| {});
    d.go(Folder::Inbox);
    d.w.app.cursor = Some(1);
    let me = d.me.clone();
    let id = d.row("Subject 1").unwrap().id;
    d.w.press('b');
    d.w.run(0.3);
    // the last row is the day picker; one up from there is "Next week"
    d.w.keys(&["ArrowUp", "ArrowUp"]);
    d.w.run(0.1);
    d.w.shot("snooze-keys");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    let until = crate::local::when::from_unix(d.app().local.snooze_of(&me, &id).expect("snoozed").until);
    assert_eq!(until.format("%a %H:%M").to_string(), "Mon 08:00");
    assert_eq!(d.rows(), ["Subject 0", "Subject 2", "Subject 3"]);
    // Enter with nothing chosen does nothing
    d.w.press('b');
    d.w.run(0.3);
    d.w.key("Enter");
    d.w.run(0.3);
    assert_eq!(d.popup_kind(), "snooze");
    d.w.key("Escape");
    d.w.run(0.3);
    assert_eq!(d.popup_kind(), "");
}

/// n and p go from message to message; o and Enter open and fold the one they're at, and r
/// answers it.
#[test]
fn from_message_to_message() {
    let mut d = desk(
        "keymsgs",
        |s| {
            let m = s.mail_from("Ron <ron@x.com>", "Trip", "Text one.", None, &["INBOX"], 700);
            for (k, who) in ["Noa <noa@x.com>", "Lior <lior@x.com>", "Ron <ron@x.com>", "Noa <noa@x.com>", "Maya <maya@x.com>"].iter().enumerate() {
                s.mail_from(who, "Re: Trip", &format!("Text {}.", ["two", "three", "four", "five", "six"][k]), Some(&m.thread), &["INBOX"], 600 - 100 * k as i64);
            }
        },
        |_| {},
    );
    d.open("Trip");
    let ids = d.app().shown_messages();
    let expanded = |d: &Desk| -> Vec<usize> { ids.iter().enumerate().filter(|(_, m)| d.app().expanded.contains(*m)).map(|m| m.0).collect() };
    assert_eq!(expanded(&d), [5]);
    d.w.press('p');
    d.w.run(0.3);
    assert_eq!((d.app().msg_focus, expanded(&d)), (Some(4), vec![5]), "it's only marked");
    assert!(d.w.sees("3") && !d.app().show_all_msgs, "{:?}", d.w.texts());
    d.w.shot("message-marked");
    d.w.press('o');
    d.w.run(0.4);
    assert_eq!(expanded(&d), [4, 5]);
    d.w.key("Enter");
    d.w.run(0.4);
    assert_eq!(expanded(&d), [5]);
    // into those that are folded away
    d.w.press('p');
    d.w.run(0.4);
    assert_eq!((d.app().msg_focus, d.app().show_all_msgs, expanded(&d)), (Some(3), true, vec![5]));
    // answered: this one, right under it
    d.w.press('r');
    d.w.run(0.6);
    assert_eq!((d.compose().answers.as_str(), d.compose().to.list[0].email.as_str(), d.compose().inline), (ids[3].as_str(), "ron@x.com", true));
    d.w.shot("message-answered");
    d.w.write("Sure");
    assert_eq!(d.compose().body.trim(), "Sure");
}

#[test]
fn message_windows() {
    let (mut d, _g2) = two_accounts("keywin", |s| mails(s, 5), |s| mails(s, 2), |_| {});
    d.write_to("ron@x.com", "One");
    d.w.write("first");
    d.w.key("shift+Escape");
    d.w.run(0.3);
    // back in the mail, and it's still open
    assert_eq!((d.app().composes.len(), d.app().writing()), (1, None));
    d.w.press('j');
    assert_eq!(d.app().cursor, Some(0));
    d.w.key("Escape");
    d.w.run(0.3);
    let one = d.app().composes[0].id;
    assert_eq!(d.app().writing(), Some(one), "Esc is the way into it");
    d.w.write(" and more");
    assert_eq!(d.compose().body, "first and more");
    // a second one, and between the two
    d.w.key("shift+Escape");
    d.w.press('c');
    d.w.run(0.6);
    d.w.write("noa@x.com\n");
    let two = d.app().composes[1].id;
    d.w.key("Tab");
    d.w.write("Two");
    d.w.key("ctrl+Period");
    d.w.run(0.3);
    assert_eq!(d.app().writing(), Some(one));
    d.w.write("!");
    assert_eq!(d.app().composes[0].body, "first and more!");
    d.w.key("ctrl+Comma");
    d.w.run(0.3);
    assert_eq!(d.app().writing(), Some(two));
    d.w.write("nd");
    assert_eq!(d.app().composes[1].subject, "Twond", "in the box it was in");
    d.w.key("shift+Escape");
    d.w.run(0.3);
    assert_eq!(d.app().writing(), None, "the other window doesn't take the keyboard");
    d.w.key("ctrl+Period");
    d.w.run(0.3);
    assert_eq!(d.app().writing(), Some(one));
    // who it's from
    d.w.key("ctrl+shift+F");
    d.w.run(0.5);
    d.w.shot("from-keys");
    assert!(d.menu_open() && d.w.sees("work.keywin@gmail.com"));
    d.w.keys(&["ArrowDown", "Enter"]);
    d.w.run(0.5);
    d.calm();
    assert_eq!((d.app().composes[0].from.email.as_str(), d.menu_open()), ("work.keywin@gmail.com", false));
    d.w.write(" ok");
    assert!(d.app().composes[0].body.ends_with(" ok"), "typing goes on in the text: {:?}", d.app().composes[0].body);
    // a full screen one
    d.w.key("shift+Escape");
    d.w.press('d');
    d.w.run(0.6);
    assert!(d.app().composes.len() == 3 && d.app().composes[2].maximized);
    d.w.shot("compose-full");
}

#[test]
fn spelling_by_keyboard() {
    if !crate::spell::available() {
        return;
    }
    let mut d = desk("keyspell", |s| mails(s, 2), |_| {});
    d.write_to("ron@x.com", "Words");
    d.w.write("A good sentense about notihng here.");
    d.w.key("ctrl+Home");
    d.w.key("ctrl+M");
    d.w.run(0.5);
    d.w.shot("spell-keys");
    assert!(d.menu_open() && d.w.sees("sentence") && d.w.sees("Ignore"), "{:?}", d.w.texts());
    d.w.key("Enter");
    d.w.run(0.4);
    assert_eq!((d.compose().body.as_str(), d.menu_open()), ("A good sentence about notihng here.", false));
    d.w.key("ctrl+M");
    d.w.run(0.5);
    assert!(d.w.sees("nothing"), "{:?}", d.w.texts());
    d.w.key("Enter");
    d.w.run(0.4);
    assert_eq!(d.compose().body, "A good sentence about nothing here.");
    d.w.key("ctrl+M");
    d.w.run(0.4);
    assert_eq!((d.menu_open(), d.w.toast().as_str()), (false, "No misspelled words found."));
    d.w.key("End");
    d.w.write(" Yes.");
    assert!(d.compose().body.contains("Yes."));
}

#[test]
fn tabs_by_keyboard() {
    let mut d = desk(
        "keytabs",
        |s| {
            mails(s, 3);
            s.mail_from("Shop <shop@x.com>", "Sale", "Buy", None, &["INBOX", "CATEGORY_PROMOTIONS"], 1);
        },
        |s| {
            let me = s.active.clone();
            s.no_tabs.insert(me, false);
        },
    );
    d.go(Folder::Inbox);
    assert!(d.app().tabs_on());
    d.sign("`");
    d.calm();
    assert_eq!((d.app().folder.clone(), d.rows()), (Folder::Tab(CAT_PROMOTIONS.into()), vec!["Sale".to_string()]));
    d.sign("`");
    assert_eq!(d.app().folder, Folder::Tab(CAT_SOCIAL.into()));
    d.sign("~");
    d.sign("~");
    d.calm();
    assert_eq!(d.app().folder, Folder::Inbox);
    d.sign("~");
    assert_eq!(d.app().folder, Folder::Tab(CAT_UPDATES.into()));
}

/// On the settings page (and in an empty list) there is nothing to archive, delete or mark:
/// the keys for that must not reach the mail behind it.
#[test]
fn keys_with_nothing_to_act_on() {
    let mut d = desk("keynothing", |s| mails(s, 5), |_| {});
    d.go(Folder::Inbox);
    d.w.app.cursor = Some(1);
    let all = |d: &Desk| (0..5).map(|k| d.labels(&format!("Subject {k}"))).collect::<Vec<_>>();
    let before = all(&d);
    let nothing = |d: &mut Desk, place: &str| {
        let kept = (d.app().folder.clone(), d.app().selected.clone());
        let changes = |d: &Desk| d.g.now().log.iter().filter(|l| l.starts_with("POST") && !l.contains("batch/gmail")).count();
        let asked = changes(d);
        for k in ["e", "y", "s", "x", "m", "b", "v", "l", "r", "a", "f", "z", "o"] {
            d.w.press(k.chars().next().unwrap());
            d.w.run(0.1);
            assert!(d.app().popup.is_none() && d.app().toasts.is_empty() && d.app().composes.is_empty(), "{place}: \"{k}\" {:?} {}", d.popup_kind(), d.w.said());
        }
        for k in ["Delete", "Enter", "shift+I", "shift+U", "Plus", "Minus", "Equals"] {
            d.w.key(k);
            d.w.run(0.1);
            assert!(d.app().popup.is_none() && d.app().toasts.is_empty(), "{place}: {k} {:?} {}", d.popup_kind(), d.w.said());
        }
        for k in ["#", "!", "[", "]", "_", ";", ":", ",", "."] {
            d.sign(k);
            d.w.run(0.1);
            assert!(d.app().popup.is_none() && d.app().toasts.is_empty(), "{place}: {k} {:?} {}", d.popup_kind(), d.w.said());
        }
        d.w.keys(&["Escape"]);
        d.calm();
        assert_eq!((changes(d), kept), (asked, (d.app().folder.clone(), d.app().selected.clone())), "{place}");
    };
    d.w.app.acts.push(crate::app::Act::Settings);
    d.w.run(0.5);
    nothing(&mut d, "settings");
    assert_eq!(all(&d), before);
    d.go(Folder::Label(STARRED.into()));
    assert!(d.rows().is_empty());
    nothing(&mut d, "empty list");
    assert_eq!(all(&d), before);
}

/// The settings page scrolls with the keys, and Esc in one of its boxes only leaves the box.
#[test]
fn the_settings_by_keyboard() {
    let mut d = desk("keysettings", |s| mails(s, 3), |_| {});
    d.w.app.acts.push(crate::app::Act::Settings);
    d.w.run(0.6);
    let top = |d: &Desk| d.w.find("Density:").map(|r| r.top());
    let start = top(&d).expect("one of the first lines");
    d.w.key("ArrowDown");
    d.w.run(0.5);
    assert!((start - top(&d).unwrap() - 80.0).abs() < 1.0, "{start} {:?}", top(&d));
    d.w.key("ArrowUp");
    d.w.run(0.5);
    assert_eq!(top(&d), Some(start));
    d.w.key("Space");
    d.w.run(0.6);
    assert!(top(&d).is_none_or(|y| y < start - 400.0), "{:?}", top(&d));
    d.w.key("End");
    d.w.run(0.6);
    assert!(d.w.sees("Vacation responder:") && !d.w.sees("Theme:"));
    // written into a box: letters are text, not shortcuts, and Esc leaves it
    let sign = d.w.find("Signature:").expect("the signature is near the end");
    d.w.click(sign.center() + egui::vec2(400.0, 40.0));
    d.w.run(0.2);
    assert!(d.w.ctx.text_edit_focused());
    d.w.write("sexy");
    d.w.run(0.3);
    let me = d.me.clone();
    assert_eq!(d.app().s.signature.get(&me).map(String::as_str), Some("sexy"));
    d.w.key("Escape");
    d.w.run(0.3);
    assert!(!d.w.ctx.text_edit_focused() && d.app().page == Page::Settings, "still in the settings");
    d.w.key("Home");
    d.w.run(0.6);
    assert_eq!(top(&d), Some(start));
    // now it's the way out
    d.w.key("Escape");
    d.w.run(0.3);
    assert!(d.app().page == Page::Mail);
    assert_eq!(d.rows().len(), 3);
}
