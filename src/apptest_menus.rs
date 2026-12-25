//! More of the whole app against the stand-in (see apptest.rs): its menus and the settings that
//! are about labels, filters and mail that's to go later.

use crate::app::Popup;
use crate::apptest::{Desk, desk, mails};
use crate::fake::State;
use crate::mail::Folder;
use crate::model::*;
use crate::theme::icon;
use egui::{Pos2, pos2};
use serde_json::json;

pub(crate) fn label(s: &mut State, id: &str, name: &str) {
    s.labels.push(json!({ "id": id, "name": name, "type": "user" }));
}

impl Desk {
    /// Checks the boxes of these conversations.
    pub(crate) fn check(&mut self, subjects: &[&str]) {
        for s in subjects {
            let y = self.w.at(s).y;
            self.w.click(pos2(280.0, y));
        }
        self.w.run(0.2);
    }

    /// A button of the toolbar over the list.
    pub(crate) fn tool(&self, ic: &str) -> Pos2 {
        let found = self.w.seen().into_iter().find(|t| t.0 == ic && (t.1.center().y - 90.0).abs() < 12.0 && t.1.left() > 256.0);
        found.unwrap_or_else(|| panic!("no such button: {:?}", self.w.texts())).1.center()
    }

    /// The icon left of a text in a menu.
    fn box_of(&self, text: &str) -> String {
        let at = self.w.at(text);
        let left = self.w.seen().into_iter().filter(|t| (t.1.center().y - at.y).abs() < 6.0 && t.1.right() < at.x && at.x - t.1.right() < 120.0 && t.0.chars().count() == 1);
        left.last().map(|t| t.0).unwrap_or_default()
    }

    pub(crate) fn popup_kind(&self) -> &'static str {
        match &self.app().popup {
            None => "",
            Some(Popup::Labels { mv: false, .. }) => "labels",
            Some(Popup::Labels { mv: true, .. }) => "move",
            Some(Popup::Snooze { .. }) => "snooze",
            Some(Popup::Label { .. }) => "new label",
            Some(_) => "other",
        }
    }
}

#[test]
fn label_as() {
    let mut d = desk(
        "labelas",
        |s| {
            mails(s, 6);
            label(s, "Label_5", "Work");
            label(s, "Label_6", "Home/Garden");
            label(s, "Label_7", "עבודה");
            let id = s.mail.iter().find(|m| m.read().subject == "Subject 1").unwrap().id.clone();
            s.relabel(&id, &["Label_5"], &[]);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.check(&["Subject 1", "Subject 2"]);
    // by the button: the menu is right under it
    let button = d.tool(icon::LABEL);
    d.w.click(button);
    d.w.run(0.3);
    assert_eq!(d.popup_kind(), "labels");
    let title = d.w.find("Label as:").unwrap();
    assert!((title.left() - button.x).abs() < 60.0 && title.top() > button.y && title.top() < button.y + 60.0, "{title:?} for {button:?}");
    d.w.shot("label-as");
    // one of the two has it: a click gives it to both, the next takes it off, the third leaves it
    assert_eq!((d.box_of("Work").as_str(), d.box_of("Home/Garden").as_str()), (icon::BOX_PARTIAL, icon::BOX));
    d.w.tap("Work");
    assert_eq!(d.box_of("Work"), icon::BOX_CHECKED);
    d.w.tap("Work");
    assert_eq!(d.box_of("Work"), icon::BOX);
    d.w.tap("Work");
    assert_eq!(d.box_of("Work"), icon::BOX_PARTIAL);
    assert!(!d.w.sees("Apply") && d.w.sees("Create new"));
    d.w.tap("Work");
    d.w.tap("Apply");
    d.w.run(0.2);
    assert_eq!((d.popup_kind(), d.w.toast().as_str()), ("", "2 conversations added to \"Work\"."));
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.labels("Subject 2").as_str()), ("INBOX,Label_5", "INBOX,Label_5"));
    d.w.press('z');
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.labels("Subject 2").as_str()), ("INBOX,Label_5", "INBOX"), "each as it was");

    // by keyboard: a part of the name, and Enter
    if d.app().selected.is_empty() {
        d.check(&["Subject 1", "Subject 2"]);
    }
    d.w.press('l');
    d.w.run(0.3);
    d.w.write("gard");
    d.w.run(0.1);
    assert_eq!(d.box_of("Home/Garden"), icon::BOX);
    d.w.key("Enter");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.popup_kind(), d.labels("Subject 1").as_str(), d.labels("Subject 2").as_str()), ("", "INBOX,Label_5,Label_6", "INBOX,Label_6"));

    // with the arrows (Home/Garden, Work, then the Hebrew one)
    if d.app().selected.is_empty() {
        d.check(&["Subject 2"]);
    } else {
        d.check(&["Subject 1"]);
    }
    assert_eq!(d.app().selected.len(), 1);
    d.w.press('l');
    d.w.run(0.3);
    d.w.keys(&["ArrowDown", "ArrowDown", "ArrowDown", "ArrowUp", "Enter"]);
    d.w.run(0.2);
    d.calm();
    assert_eq!(d.labels("Subject 2"), "INBOX,Label_5,Label_6");

    // a name there isn't: it's made, and put on them
    if d.app().selected.is_empty() {
        d.check(&["Subject 3"]);
    }
    d.w.press('l');
    d.w.run(0.3);
    d.w.write("Taxes");
    d.w.run(0.1);
    assert!(d.w.sees("\"Taxes\" (create new)") && d.w.sees("No label is called that."), "{:?}", d.w.texts());
    d.w.key("Enter");
    d.w.run(0.3);
    assert_eq!(d.popup_kind(), "new label");
    d.w.run(0.3);
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    let made = d.g.now().labels.iter().find(|l| l["name"] == "Taxes").and_then(|l| l["id"].as_str().map(String::from)).expect("a new label");
    assert!(d.g.now().mail.iter().any(|m| m.labels.contains(&made)), "nothing has it");
    assert!(d.w.sees("Taxes"), "it's at the left");
}

#[test]
fn a_menu_closes_where_it_should() {
    let mut d = desk(
        "shut",
        |s| {
            mails(s, 6);
            label(s, "Label_5", "Work");
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.check(&["Subject 1"]);
    for (ic, kind) in [(icon::LABEL, "labels"), (icon::MOVE, "move"), (icon::CLOCK, "snooze")] {
        let b = d.tool(ic);
        d.w.click(b);
        d.w.run(0.3);
        assert_eq!(d.popup_kind(), kind);
        // the button again
        d.w.click(b);
        d.w.run(0.3);
        assert_eq!(d.popup_kind(), "", "{kind} stays open when its button is clicked");
        d.w.click(b);
        d.w.run(0.3);
        assert_eq!(d.popup_kind(), kind, "{kind} doesn't open any more");
        // Esc: only the menu goes
        d.w.key("Escape");
        d.w.run(0.2);
        assert_eq!((d.popup_kind(), d.app().selected.len()), ("", 1), "Esc in {kind}");
        // somewhere else
        d.w.click(b);
        d.w.run(0.3);
        d.w.click(pos2(900.0, 700.0));
        d.w.run(0.3);
        assert_eq!((d.popup_kind(), d.app().open.is_none()), ("", true), "a click elsewhere, {kind}");
        // from one to the other
        d.w.click(b);
        d.w.run(0.3);
        let other = d.tool(if kind == "labels" { icon::MOVE } else { icon::LABEL });
        d.w.click(other);
        d.w.run(0.3);
        assert_eq!(d.popup_kind(), if kind == "labels" { "move" } else { "labels" });
        d.w.key("Escape");
        d.w.run(0.2);
    }
    assert_eq!(d.labels("Subject 1"), "INBOX");
}

#[test]
fn moved_from_every_place() {
    let mut d = desk(
        "move",
        |s| {
            mails(s, 8);
            label(s, "Label_5", "Work");
            label(s, "Label_6", "Home");
            s.mail_from("Ron <ron@x.com>", "Old one", "x", None, &[], 5000);
        },
        |_| {},
    );
    let to = |d: &mut Desk, subject: &str, name: &str| {
        let k = d.rows().iter().position(|r| r == subject).unwrap_or_else(|| panic!("{subject}: {:?}", d.rows()));
        d.w.app.cursor = Some(k);
        d.w.press('v');
        d.w.run(0.3);
        assert_eq!(d.popup_kind(), "move");
        d.w.write(name);
        d.w.run(0.1);
        d.w.key("Enter");
        d.w.run(0.2);
        assert_eq!(d.popup_kind(), "");
        d.calm();
        (d.labels(subject), d.rows().iter().any(|r| r == subject))
    };
    // out of the inbox
    d.go(Folder::Inbox);
    assert_eq!(to(&mut d, "Subject 1", "wor"), ("Label_5".into(), false));
    assert_eq!(d.w.toast(), "Conversation moved to \"Work\".");
    d.w.press('z');
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.rows().contains(&"Subject 1".to_string())), ("INBOX", true));
    assert_eq!(to(&mut d, "Subject 1", "wor"), ("Label_5".into(), false));
    // from All Mail: it's still there, and not in the inbox any more
    d.go(Folder::All);
    assert_eq!(to(&mut d, "Subject 2", "Home"), ("Label_6".into(), true));
    assert_eq!(to(&mut d, "Old one", "Inbox"), ("INBOX".into(), true));
    // from one label to another
    d.go(Folder::Label("Label_5".into()));
    assert_eq!(d.rows(), ["Subject 1"]);
    assert_eq!(to(&mut d, "Subject 1", "Home"), ("Label_6".into(), false));
    // from a search
    d.w.app.acts.push(crate::app::Act::Search("Subject".into()));
    d.w.run(0.2);
    d.calm();
    assert_eq!(to(&mut d, "Subject 4", "Work"), ("Label_5".into(), true));
    d.w.press('z');
    d.calm();
    assert_eq!(d.labels("Subject 4"), "INBOX");
    // to the trash and to spam, and back out of them
    d.go(Folder::Inbox);
    assert_eq!(to(&mut d, "Subject 4", "Trash"), ("TRASH".into(), false));
    assert_eq!(to(&mut d, "Subject 5", "Spam"), ("SPAM".into(), false));
    d.go(Folder::Label(SPAM.into()));
    assert_eq!(to(&mut d, "Subject 5", "Inbox"), ("INBOX".into(), false));
    d.go(Folder::Label(TRASH.into()));
    assert_eq!(to(&mut d, "Subject 4", "Work"), ("Label_5".into(), false));
}

#[test]
fn snoozed_and_back() {
    let mut d = desk("snooze", |s| mails(s, 5), |_| {});
    d.go(Folder::Inbox);
    let me = d.me.clone();
    d.w.app.cursor = Some(1);
    d.w.press('b');
    d.w.run(0.3);
    assert_eq!(d.popup_kind(), "snooze");
    assert!(d.w.sees("Snooze until…") && d.w.sees("Pick date & time") && !d.w.sees("Unsnooze"));
    d.w.tap("Tomorrow");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.said().starts_with("Snoozed until Tomorrow, 8:00"), "{}", d.w.said());
    assert_eq!((d.labels("Subject 1").as_str(), d.rows().len(), d.app().local.snoozed.iter().filter(|s| s.acct == me).count()), ("", 4, 1));
    // taken back at once
    d.w.press('z');
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.rows().len(), d.app().local.snoozed.iter().filter(|s| s.acct == me).count()), ("INBOX", 5, 0));
    // two of them, for a day of one's own
    d.check(&["Subject 1", "Subject 2"]);
    let b = d.tool(icon::CLOCK);
    d.w.click(b);
    d.w.run(0.3);
    d.w.tap("Pick date & time");
    d.w.run(0.4);
    d.w.shot("snooze-pick");
    assert!(d.w.sees("Cancel") && d.w.sees("Date") && d.w.sees("Time"), "{:?}", d.w.texts());
    // a time that's typed, and one from the list
    let time = d.w.at("8:00 AM");
    d.w.click(time);
    d.w.key("ctrl+A");
    d.w.write("99");
    d.w.tap("Save");
    d.w.run(0.3);
    assert_eq!((d.popup_kind(), d.w.toast().as_str()), ("snooze", "Please enter a time, like 8:00 AM."));
    d.w.click(time);
    d.w.key("ctrl+A");
    d.w.write("9:05 pm");
    d.w.shot("snooze-typed");
    let drop = d.w.at(icon::DROP);
    d.w.click(drop);
    d.w.run(0.4);
    d.w.shot("snooze-times");
    assert!(d.w.sees("9:15 PM"), "{:?}", d.w.texts());
    d.w.tap("9:30 PM");
    d.w.run(0.3);
    assert!(d.w.sees("9:30 PM") && !d.w.sees("9:15 PM"));
    let time = d.w.at("9:30 PM");
    d.w.click(time);
    d.w.key("ctrl+A");
    d.w.write("9:05 pm");
    d.w.tap("Save");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.said().starts_with("2 conversations snoozed until Tomorrow, 9:05 PM"), "{}", d.w.said());
    assert_eq!(d.rows().len(), 3);
    d.go(Folder::Label(SNOOZED.into()));
    let mut rows = d.rows();
    rows.sort();
    assert_eq!(rows, ["Subject 1", "Subject 2"]);
    d.w.shot("snoozed");
    d.check(&["Subject 1"]);
    d.w.tap("Unsnooze");
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.labels("Subject 1").as_str(), d.rows()), ("INBOX", vec!["Subject 2".to_string()]));
    // the helper brings the other one back when it's time
    crate::local::update(|l| l.snoozed.iter_mut().filter(|s| s.acct == me).for_each(|s| s.until = 1000));
    let l = crate::local::load();
    let done = crate::local::run_due(d.app().accts[0].api.as_ref().unwrap(), &me, &l);
    assert_eq!(done.len(), 1);
    assert_eq!(d.labels("Subject 2"), "INBOX,UNREAD");
    assert!(d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads.is_empty())), "{:?}", d.rows());
}

/// The menu of a label at the left, and Settings > Labels.
#[test]
fn labels_changed() {
    let mut d = desk(
        "labels",
        |s| {
            mails(s, 4);
            label(s, "Label_5", "Work");
            label(s, "Label_6", "Work/Plans");
            label(s, "Label_7", "Attic");
            let id = s.mail[0].id.clone();
            s.relabel(&id, &["Label_7"], &[]);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    let left = |d: &Desk| -> Vec<String> { d.w.seen().into_iter().filter(|t| t.1.right() < 250.0 && t.1.top() > d.w.at("Labels").y).map(|t| t.0).filter(|t| t.chars().count() > 1).collect() };
    let of = |d: &Desk, id: &str| d.g.now().labels.iter().find(|l| l["id"] == id).cloned().unwrap_or_default();
    let dots = |d: &mut Desk, name: &str| {
        let y = d.w.seen().into_iter().find(|t| t.0 == name && t.1.right() < 250.0).unwrap_or_else(|| panic!("no {name} at the left")).1.center().y;
        let p = pos2(100.0, y);
        if y > 780.0 {
            // (what it says at the bottom left lies over it)
            assert!(d.w.until(20.0, |a| a.toasts.is_empty()));
            d.w.run(1.0);
        }
        d.w.hover(p);
        d.w.run(0.1);
        let dots = d.w.seen().into_iter().find(|t| t.0 == icon::MORE_V && (t.1.center().y - p.y).abs() < 8.0 && t.1.right() < 256.0).unwrap_or_else(|| panic!("no ⋮ at {name}")).1.center();
        d.w.click(dots);
        d.w.run(0.3);
        assert!(d.w.sees("Label color") && d.w.sees("Add sublabel"), "{:?}", d.w.texts());
    };
    assert_eq!(left(&d), ["Attic", "Work", "Plans"]);
    // a color
    dots(&mut d, "Work");
    d.w.shot("label-menu");
    let head = d.w.at("Label color");
    d.w.click(head + egui::vec2(0.0, 26.0));
    d.w.run(0.3);
    d.calm();
    assert!(of(&d, "Label_5")["color"]["backgroundColor"].as_str().is_some_and(|c| c.starts_with('#')), "{}", of(&d, "Label_5"));
    d.w.key("Escape");
    d.w.run(0.2);
    // its rows don't say so any more
    let chip = |d: &Desk| d.w.seen().iter().any(|t| t.0 == "Attic" && t.1.left() > 256.0);
    assert!(chip(&d));
    let in_menu = |d: &mut Desk, head: &str, what: &str| {
        let y = d.w.at(head).y;
        let at = d.w.seen().into_iter().find(|t| t.0 == what && t.1.top() > y).unwrap_or_else(|| panic!("no {what}")).1.center();
        d.w.click(at);
        d.w.run(0.3);
        d.calm();
    };
    dots(&mut d, "Attic");
    in_menu(&mut d, "In message list", "Hide");
    assert_eq!((of(&d, "Label_7")["messageListVisibility"].as_str(), chip(&d)), (Some("hide"), false));
    d.w.key("Escape");
    d.w.run(0.6);
    dots(&mut d, "Attic");
    in_menu(&mut d, "In message list", "Show");
    assert_eq!((of(&d, "Label_7")["messageListVisibility"].as_str(), chip(&d)), (Some("show"), true));
    d.w.key("Escape");
    d.w.run(0.6);
    // hidden, and listed under "More" from then on
    dots(&mut d, "Attic");
    in_menu(&mut d, "In label list", "Hide");
    assert_eq!(of(&d, "Label_7")["labelListVisibility"], "labelHide");
    assert_eq!(left(&d), ["Work", "Plans"]);
    d.w.tap("More");
    d.w.run(0.3);
    assert!(left(&d).contains(&"Attic".to_string()));
    // another name: what's under it goes along
    dots(&mut d, "Work");
    d.w.tap("Edit");
    d.w.run(0.4);
    assert!(d.w.sees("Edit label"));
    d.w.key("ctrl+A");
    d.w.write("Office");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert_eq!((of(&d, "Label_5")["name"].as_str(), of(&d, "Label_6")["name"].as_str()), (Some("Office"), Some("Office/Plans")));
    // one under it
    dots(&mut d, "Office");
    d.w.tap("Add sublabel");
    d.w.run(0.4);
    d.w.write("Bills");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert!(d.g.now().labels.iter().any(|l| l["name"] == "Office/Bills"), "{:?}", d.g.now().labels);
    // out of the label it's in, by its box; the name of another one isn't taken
    dots(&mut d, "Plans");
    d.w.tap("Edit");
    d.w.run(0.4);
    d.w.shot("label-edit");
    assert!(d.w.sees("Edit label") && d.w.sees("Nest label under:") && d.w.seen().iter().any(|t| t.0 == "Office" && t.1.left() > 256.0), "{:?}", d.w.texts());
    d.w.tap("Nest label under:");
    d.w.run(0.1);
    d.w.key("ctrl+A");
    d.w.write("office");
    d.w.run(0.2);
    d.w.shot("label-taken");
    assert!(d.w.sees("The label name you have chosen already exists. Please try another name."));
    d.w.key("Enter");
    d.w.run(0.2);
    assert_eq!(d.popup_kind(), "new label", "it stays open");
    d.w.key("ctrl+A");
    d.w.write("Plans");
    d.w.tap("Save");
    d.w.run(0.3);
    d.calm();
    assert_eq!(of(&d, "Label_6")["name"], "Plans");
    // ... and into another one, chosen in the list
    d.w.run(1.0);
    dots(&mut d, "Plans");
    d.w.tap("Edit");
    d.w.run(0.4);
    d.w.tap("Nest label under:");
    d.w.run(0.2);
    d.w.key("Enter");
    d.w.run(0.2);
    assert_eq!(d.popup_kind(), "new label", "it needs one to be in");
    d.w.tap("Please select a parent…");
    d.w.run(0.4);
    d.w.shot("label-parents");
    let list = |d: &Desk| -> Vec<String> { d.w.seen().into_iter().filter(|t| t.1.left() > 500.0 && t.1.left() < 900.0 && t.1.top() > d.w.at("Nest label under:").y + 45.0).map(|t| t.0).filter(|t| t.chars().count() > 1 && t != "Save" && t != "Cancel").collect() };
    assert_eq!(list(&d), ["Attic", "Office", "Bills"], "not itself");
    let bills = d.w.seen().into_iter().filter(|t| t.0 == "Bills" && t.1.left() > 500.0).next_back().unwrap().1.center();
    d.w.click(bills);
    d.w.run(0.4);
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert_eq!(of(&d, "Label_6")["name"], "Office/Bills/Plans");

    // Settings > Labels
    d.w.tap("Manage labels");
    d.w.run(0.4);
    d.calm();
    d.w.shot("labels-tab");
    assert!(d.w.sees("Show in label list") && d.w.sees("Actions"));
    let act = |d: &mut Desk, name: &str, what: &str| {
        let y = d.w.seen().into_iter().find(|t| t.0 == name && t.1.left() > 260.0).unwrap_or_else(|| panic!("no {name} in the settings")).1.center().y;
        let at = d.w.seen().into_iter().find(|t| t.0 == what && (t.1.center().y - y).abs() < 6.0 && t.1.left() > 260.0).unwrap().1.center();
        d.w.click(at);
        d.w.run(0.3);
    };
    act(&mut d, "Attic", "show");
    d.calm();
    assert_eq!(of(&d, "Label_7")["labelListVisibility"], "labelShow");
    act(&mut d, "Office", "show if unread");
    d.calm();
    assert_eq!(of(&d, "Label_5")["labelListVisibility"], "labelShowIfUnread");
    // (the second "hide" of a line is for the rows of the list)
    let y = d.w.seen().into_iter().find(|t| t.0 == "Attic" && t.1.left() > 260.0).unwrap().1.center().y;
    let hide = d.w.seen().into_iter().filter(|t| t.0 == "hide" && (t.1.center().y - y).abs() < 6.0).next_back().unwrap().1.center();
    d.w.click(hide);
    d.w.run(0.3);
    d.calm();
    assert_eq!((of(&d, "Label_7")["labelListVisibility"].as_str(), of(&d, "Label_7")["messageListVisibility"].as_str()), (Some("labelShow"), Some("hide")));
    act(&mut d, "Attic", "edit");
    d.w.key("ctrl+A");
    d.w.write("Loft");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert_eq!(of(&d, "Label_7")["name"], "Loft");
    act(&mut d, "Loft", "remove");
    assert!(d.w.sees("Delete the label \"Loft\"?"), "{:?}", d.w.texts());
    d.w.tap("Delete");
    d.w.run(0.3);
    d.calm();
    assert!(of(&d, "Label_7").is_null());
    assert_eq!(d.labels("Subject 0"), "INBOX,UNREAD", "its mail stays");
    d.w.tap("Create new label");
    d.w.run(0.4);
    d.w.write("Garden");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert!(d.g.now().labels.iter().any(|l| l["name"] == "Garden"));
    assert!(d.w.seen().iter().any(|t| t.0 == "Garden" && t.1.left() > 260.0));
}

#[test]
fn filters_made_and_changed() {
    let mut d = desk(
        "filters",
        |s| {
            mails(s, 6);
            label(s, "Label_5", "Work");
            s.filters.push(json!({ "id": "f1", "criteria": { "from": "p1@x.com" }, "action": { "addLabelIds": ["STARRED"], "removeLabelIds": [] } }));
            s.filters.push(json!({ "id": "f2", "criteria": { "subject": "big", "size": 5242880, "sizeComparison": "larger" }, "action": { "addLabelIds": ["Label_5"], "removeLabelIds": ["INBOX"] } }));
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.w.app.acts.push(crate::app::Act::Settings);
    d.w.run(0.3);
    d.w.tap("Filters and Blocked Addresses");
    d.w.run(0.3);
    d.calm();
    d.w.shot("filters");
    assert!(d.w.sees("Matches: from:(p1@x.com)") && d.w.sees("Matches: subject:(big) larger:5M") && d.w.sees("Do this: Skip Inbox, Apply label \"Work\""), "{:?}", d.w.texts());
    let act = |d: &mut Desk, row: &str, what: &str| {
        let y = d.w.at(row).y;
        let at = d.w.seen().into_iter().filter(|t| t.0 == what).map(|t| t.1.center()).min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs())).unwrap();
        d.w.click(at);
        d.w.run(0.4);
    };
    // changed: what the form has no place for stays
    act(&mut d, "subject:(big)", "edit");
    assert!(d.w.sees("Edit the filter") && d.w.sees("greater than") && d.w.sees("MB") && d.w.sees("5"), "{:?}", d.w.texts());
    d.w.shot("filter-edit");
    d.w.tap("Continue");
    d.w.run(0.3);
    d.w.shot("filter-edit-2");
    d.w.tap("Mark as read");
    d.w.tap("Update filter");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.w.said(), "Your filter was updated.");
    let f = d.g.now().filters.clone();
    assert_eq!(f.len(), 2, "{f:?}");
    let new = f.iter().find(|f| f["criteria"]["subject"] == "big").unwrap();
    assert!(new["id"] != "f2" && new["criteria"]["size"] == 5242880 && new["action"]["removeLabelIds"].as_array().unwrap().len() == 2, "{new}");
    assert!(d.w.sees("Skip Inbox, Mark as read, Apply label \"Work\""), "{:?}", d.w.texts());
    // looked at and left as it was: nothing is asked of Gmail
    d.g.now().log.clear();
    act(&mut d, "from:(p1@x.com)", "edit");
    d.w.tap("Continue");
    d.w.run(0.3);
    d.w.tap("Update filter");
    d.w.run(0.3);
    d.calm();
    assert!(!d.g.now().log.iter().any(|l| l.contains("filters")), "{:?}", d.g.now().log);
    // … or only used on the mail that's there
    act(&mut d, "from:(p1@x.com)", "edit");
    d.w.tap("Continue");
    d.w.run(0.3);
    d.calm();
    d.w.tap("Also apply filter to 1 matching conversation.");
    d.w.tap("Update filter");
    d.w.run(0.3);
    d.calm();
    assert!(d.labels("Subject 1").contains("STARRED"), "{}", d.labels("Subject 1"));
    assert!(d.g.now().filters.iter().any(|f| f["id"] == "f1"));
    // a new one, from the mail that's there
    d.w.tap("Create a new filter");
    d.w.run(0.4);
    assert!(d.w.sees("Create a filter"));
    let field = d.w.at("Subject");
    d.w.click(field + egui::vec2(220.0, 0.0));
    d.w.write("Subject 3");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.w.tap("Apply the label:");
    d.w.run(0.3);
    d.w.shot("filter-labels");
    d.w.tap("Work");
    d.w.run(0.3);
    d.w.tap("Skip the Inbox (Archive it)");
    d.calm();
    d.w.tap("Also apply filter to 1 matching conversation.");
    d.w.shot("filter-new");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.w.said(), "Your filter was created.");
    assert_eq!(d.labels("Subject 3"), "Label_5,UNREAD");
    assert_eq!(d.g.now().filters.len(), 3);
    // ... with a label that's made for it
    d.w.tap("Create a new filter");
    d.w.run(0.4);
    let field = d.w.at("Subject");
    d.w.click(field + egui::vec2(220.0, 0.0));
    d.w.write("Subject 4");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.w.tap("Apply the label:");
    d.w.run(0.3);
    d.w.tap("New label…");
    d.w.run(0.3);
    d.w.write("Fourth");
    d.calm();
    d.w.tap("Also apply filter to 1 matching conversation.");
    d.w.shot("filter-new-label");
    d.w.tap("Create filter");
    d.w.run(0.3);
    d.calm();
    let made = d.g.now().labels.iter().find(|l| l["name"] == "Fourth").expect("the new label")["id"].as_str().unwrap().to_string();
    assert!(d.labels("Subject 4").contains(&made), "{}", d.labels("Subject 4"));
    assert!(d.g.now().filters.iter().any(|f| f["action"]["addLabelIds"][0] == made.as_str()));
    assert!(d.w.seen().iter().any(|t| t.0 == "Fourth" && t.1.left() < 250.0), "it's in the left column");
    // deleted
    act(&mut d, "from:(p1@x.com)", "delete");
    assert!(d.w.sees("Delete this filter?"));
    d.w.tap("OK");
    d.w.run(0.3);
    d.calm();
    assert!(!d.g.now().filters.iter().any(|f| f["id"] == "f1") && !d.w.sees("from:(p1@x.com)"));
}

/// Scheduled with the menu next to "Send", cancelled, and deleted with its conversation.
#[test]
fn scheduled_mail() {
    let mut d = desk("sched", |s| mails(s, 4), |_| {});
    let me = d.me.clone();
    let waiting = |d: &Desk| d.app().local.scheduled.iter().filter(|s| s.acct == me).count();
    d.write_to("ron@x.com", "Later on");
    d.w.write("Not now.");
    d.w.run(0.2);
    // the arrow at "Send"
    let send = d.w.find("Send").unwrap();
    d.w.click(pos2(send.right() + 32.0, send.center().y));
    d.w.run(0.3);
    d.w.shot("send-menu");
    d.w.tap("Schedule send");
    d.w.run(0.4);
    d.w.shot("schedule");
    d.w.tap("Tomorrow morning");
    d.w.run(0.3);
    d.calm();
    assert!(d.w.said().starts_with("Send scheduled for Tomorrow, 8:00"), "{}", d.w.said());
    assert_eq!((waiting(&d), d.app().composes.len(), d.drafts().len(), d.sent().len()), (1, 0, 1, 0));
    // it's in Scheduled, and not in Drafts
    d.go(Folder::Label(DRAFT.into()));
    assert_eq!(d.rows().len(), 0);
    d.w.tap("Scheduled");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Later on"]);
    d.w.shot("scheduled");
    // "Cancel send" in the toolbar: it opens, as in Gmail
    d.check(&["Later on"]);
    d.w.tap("Cancel send");
    d.w.run(0.3);
    assert!(d.w.until(10.0, |a| !a.composes.is_empty()), "{:?}", d.w.toast());
    d.calm();
    assert_eq!((waiting(&d), d.compose().body.as_str(), d.w.said()), (0, "Not now.", "Sending cancelled. The message is back in Drafts."));

    // an answer that's to go later, and its conversation deleted
    d.w.key("Escape");
    d.w.run(0.5);
    d.calm();
    d.go(Folder::Inbox);
    d.w.tap("Subject 1");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.calm();
    d.w.press('r');
    d.w.run(0.5);
    d.w.write("Tomorrow then");
    let id = d.compose().id;
    let at = chrono::Local::now().timestamp() + 86400;
    d.w.app.acts.push(crate::app::Act::Schedule { compose: id, at });
    d.w.run(0.3);
    d.calm();
    assert_eq!(waiting(&d), 1);
    d.w.press('u');
    d.w.run(0.3);
    d.w.app.cursor = d.rows().iter().position(|r| r == "Subject 1");
    d.w.key("Delete");
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "Conversation moved to Trash. Its scheduled message won't be sent.");
    d.calm();
    assert_eq!((waiting(&d), d.rows().contains(&"Subject 1".to_string())), (0, false));
    d.w.tap("Undo");
    d.w.run(0.3);
    d.calm();
    assert_eq!((waiting(&d), d.labels("Subject 1").as_str(), d.rows().contains(&"Subject 1".to_string())), (1, "INBOX|DRAFT,INBOX", true));
    // the time has come
    crate::local::update(|l| l.scheduled.iter_mut().filter(|s| s.acct == me).for_each(|s| s.at = 1000));
    let l = crate::local::load();
    let done = crate::local::run_due(d.app().accts[0].api.as_ref().unwrap(), &me, &l);
    assert_eq!(done.len(), 1);
    assert_eq!((d.sent().len(), d.sent()[0].subject.as_str(), d.labels("Subject 1").as_str()), (1, "Re: Subject 1", "INBOX|SENT"));
    d.w.run(8.0);
    d.calm();
    assert_eq!(waiting(&d), 0);

    // thrown away on another device: it isn't sent
    d.write_to("ron@x.com", "Better not");
    d.w.write("Never mind.");
    let id = d.compose().id;
    d.w.app.acts.push(crate::app::Act::Schedule { compose: id, at });
    d.w.run(0.3);
    d.calm();
    let msg = d.g.now().drafts.values().find(|m| m.read().subject == "Better not").unwrap().id.clone();
    d.g.now().relabel(&msg, &["TRASH"], &[]);
    crate::local::update(|l| l.scheduled.iter_mut().filter(|s| s.acct == me).for_each(|s| s.at = 1000));
    let l = crate::local::load();
    let done = crate::local::run_due(d.app().accts[0].api.as_ref().unwrap(), &me, &l);
    assert_eq!((done.len(), d.sent().len(), crate::local::load().scheduled.iter().filter(|s| s.acct == me).count()), (0, 1, 0), "it went out");
}
