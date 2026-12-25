//! Who a message goes to, with the whole app (see apptest.rs): the chips and the suggestions by
//! mouse and by keyboard, the right-click menus of the text boxes, and mailto: links.

use crate::apptest::{Desk, desk, mails, two_accounts};
use crate::compose::People;
use crate::model::Address;
use crate::theme::icon;
use egui::{Modifiers, Pos2, vec2};

fn who(p: &People) -> Vec<String> {
    p.list.iter().map(|a| a.full()).collect()
}

fn someone(name: &str, email: &str) -> Address {
    Address { name: name.into(), email: email.into() }
}

impl Desk {
    /// A new message, with the cursor in To, and people this account knows.
    fn to_box(&mut self) {
        self.w.app.accts[0].contacts = vec![someone("Ron Levi", "ron@x.com"), someone("Rona Bar", "rona@y.com"), someone("Noa Cohen", "noa@x.com"), someone("", "robin@z.com"), someone("רונית כהן", "ronit@x.co.il")];
        self.w.press('c');
        self.w.run(0.6);
    }

    fn to(&self) -> Vec<String> {
        who(&self.compose().to)
    }

    fn cc(&self) -> Vec<String> {
        who(&self.compose().cc)
    }

    /// The × of the chip that says this.
    fn chip_x(&self, name: &str) -> Pos2 {
        let r = self.w.find(name).unwrap();
        self.w.seen().into_iter().filter(|t| t.0 == icon::CLOSE && (t.1.center().y - r.center().y).abs() < 6.0 && t.1.left() > r.right() - 2.0).map(|t| t.1.center()).min_by(|a, b| a.x.total_cmp(&b.x)).unwrap()
    }

    /// Which chip is selected (its place), 99 for all of them.
    fn chosen(&self) -> Option<usize> {
        self.compose().ui.chip.map(|c| if c.1 == usize::MAX { 99 } else { c.1 })
    }

    /// Right click there, and this item of the menu.
    pub(crate) fn from_menu(&mut self, at: Pos2, item: &str) {
        self.w.right_click(at);
        self.w.run(0.4);
        self.w.tap(item);
        self.w.run(1.2);
    }
}

/// Who it could be, while one types: by the arrows, by Enter, Tab and comma, by mouse; Esc puts
/// the list away.
#[test]
fn suggestions() {
    let mut d = desk("suggest", |s| mails(s, 2), |_| {});
    d.to_box();
    d.w.write("ron");
    d.w.run(0.3);
    d.w.shot("suggestions");
    for t in ["Ron Levi", "Rona Bar", "ron@x.com", "ronit@x.co.il"] {
        assert!(d.w.sees(t), "{t}: {:?}", d.w.texts());
    }
    assert!(!d.w.sees("Noa Cohen"));
    // the first is meant, unless the arrows say otherwise
    d.w.key("Enter");
    assert_eq!(d.to(), ["Ron Levi <ron@x.com>"]);
    d.w.write("ron");
    d.w.run(0.3);
    assert!(!d.w.sees("ron@x.com"), "who's there already isn't suggested again");
    d.w.key("ArrowDown");
    d.w.key("Tab");
    assert_eq!(d.compose().to.list.len(), 2);
    let second = d.to()[1].clone();
    // up from the first is the last
    d.w.write("o");
    d.w.key("ArrowUp");
    d.w.key("Enter");
    assert_eq!(d.compose().to.list.len(), 3);
    assert!(d.to()[2] != second);
    // by mouse
    d.w.write("rob");
    d.w.run(0.3);
    d.w.tap("robin@z.com");
    d.w.run(0.2);
    assert_eq!(d.to()[3], "robin@z.com");
    // the cursor is still there: someone the account doesn't know, whole or not
    d.w.write("new.person@w.org ");
    assert_eq!(d.to()[4], "new.person@w.org");
    // Esc only puts the list away; Enter then takes what's written
    d.w.write("n");
    d.w.run(0.3);
    let list = d.w.sees("noa@x.com") || d.w.sees("Noa Cohen");
    assert!(list || d.to().iter().any(|t| t.contains("Noa")), "{:?}", d.to());
    d.w.key("Escape");
    d.w.run(0.3);
    assert_eq!((d.app().composes.len(), d.compose().to.typing.as_str()), (1, "n"));
    d.w.key("Backspace");
    // a name with a comma in it, and the comma that ends it
    d.w.write("\"Levi, Dana\" <dana@x.com>,");
    assert_eq!(d.to()[5], "Levi, Dana <dana@x.com>");
    d.w.shot("many-people");
}

/// The chips with the keyboard: chosen with the arrows, taken out, copied, cut.
#[test]
fn chips_by_keyboard() {
    let mut d = desk("chipkeys", |s| mails(s, 2), |_| {});
    d.to_box();
    d.w.paste("a@x.com, b@x.com, c@x.com");
    assert_eq!(d.compose().to.list.len(), 3);
    d.w.key("ArrowLeft");
    assert_eq!(d.chosen(), Some(2));
    d.w.keys(&["ArrowLeft", "ArrowLeft", "ArrowLeft"]);
    assert_eq!(d.chosen(), Some(0));
    d.w.key("ArrowRight");
    assert_eq!(d.chosen(), Some(1));
    d.w.shot("chip-chosen");
    d.w.key("ctrl+C");
    assert_eq!(d.w.copied, "b@x.com");
    d.w.key("Delete");
    assert_eq!((d.to(), d.chosen()), (vec!["a@x.com".to_string(), "c@x.com".into()], None));
    // Backspace first shows which it'll take
    d.w.key("Backspace");
    assert_eq!((d.compose().to.list.len(), d.chosen()), (2, Some(1)));
    d.w.key("Escape");
    assert_eq!((d.app().composes.len(), d.chosen()), (1, None), "Esc lets go of it, the message stays");
    d.w.keys(&["Backspace", "Backspace"]);
    assert_eq!(d.to(), ["a@x.com"]);
    // from the last one to the right: back to where one types
    d.w.keys(&["ArrowLeft", "ArrowRight"]);
    assert_eq!(d.chosen(), None);
    d.w.write("b@x.com,");
    // all of them
    d.w.key("ctrl+A");
    assert_eq!(d.chosen(), Some(99));
    d.w.key("ctrl+X");
    assert_eq!((d.w.copied.as_str(), d.compose().to.list.len()), ("a@x.com, b@x.com", 0));
    let was = d.w.copied.clone();
    d.w.key("ctrl+shift+C");
    d.w.run(0.3);
    d.w.paste(&was);
    assert_eq!(d.cc(), ["a@x.com", "b@x.com"]);
    // what's typed puts nobody out; pasted over one that's chosen it takes its place
    d.w.key("ArrowLeft");
    d.w.write("z");
    assert_eq!((d.compose().cc.list.len(), d.compose().cc.typing.as_str(), d.chosen()), (2, "z", None));
    d.w.keys(&["Backspace", "ArrowLeft"]);
    d.w.paste("z@x.com");
    assert_eq!(d.cc(), ["a@x.com", "z@x.com"]);
}

/// The chips with the mouse: ×, chosen, changed by a double click, moved to another box, and
/// their menu.
#[test]
fn chips_by_mouse() {
    let mut d = desk("chipmouse", |s| mails(s, 2), |_| {});
    d.to_box();
    d.w.paste("Ann One <a@x.com>, b@x.com, c@x.com, d@x");
    assert_eq!(d.compose().to.list.len(), 4);
    d.w.shot("chips");
    let x = d.chip_x("b@x.com");
    d.w.click(x);
    d.w.run(0.2);
    assert_eq!(d.to(), ["Ann One <a@x.com>", "c@x.com", "d@x"]);
    // chosen by a click, and gone with a key
    d.w.tap("c@x.com");
    d.w.run(0.2);
    assert_eq!(d.chosen(), Some(1));
    d.w.key("Delete");
    assert_eq!(d.compose().to.list.len(), 2);
    // one that isn't whole: a double click, and it's put right
    let p = d.w.at("d@x");
    d.w.double_click(p);
    d.w.run(0.3);
    assert_eq!((d.compose().to.list.len(), d.compose().to.typing.as_str()), (1, "d@x"));
    d.w.write(".com\n");
    assert_eq!(d.to(), ["Ann One <a@x.com>", "d@x.com"]);
    // the menu
    let p = d.w.at("Ann One");
    d.from_menu(p, "Copy");
    assert_eq!(d.w.copied, "Ann One <a@x.com>");
    let p = d.w.at("Ann One");
    d.from_menu(p, "Edit");
    assert_eq!(d.compose().to.typing, "Ann One <a@x.com>");
    d.w.keys(&["Home"]);
    d.w.write("Mary ");
    d.w.key("Enter");
    assert_eq!(d.to(), ["d@x.com", "Mary Ann One <a@x.com>"]);
    let p = d.w.at("d@x.com");
    d.from_menu(p, "Remove");
    assert_eq!(d.to(), ["Mary Ann One <a@x.com>"]);
    // the words at the right open the other boxes
    d.w.tap("Cc");
    d.w.run(0.3);
    d.w.write("e@x.com\n");
    d.w.tap("Bcc");
    d.w.run(0.3);
    d.w.write("f@x.com\n");
    assert_eq!((d.cc(), who(&d.compose().bcc)), (vec!["e@x.com".to_string()], vec!["f@x.com".to_string()]));
    d.w.shot("three-boxes");
    // from one box to another
    let (from, to) = (d.w.at("Mary Ann One"), d.w.at("e@x.com") + vec2(150.0, 0.0));
    d.w.drag(from, to);
    d.w.run(0.3);
    assert_eq!((d.to().len(), d.cc()), (0, vec!["e@x.com".to_string(), "Mary Ann One <a@x.com>".into()]));
    // everyone in one line while something else is written; a click there opens the boxes again
    d.w.key("Tab");
    d.w.key("Tab");
    d.w.run(0.3);
    let open = |d: &Desk| ["To", "Cc", "Bcc"].iter().all(|b| d.w.texts().iter().any(|t| t == b));
    assert!(d.w.sees("Bcc: ") && !open(&d), "{:?}", d.w.texts());
    d.w.shot("one-line");
    d.w.tap("e@x.com");
    d.w.run(0.3);
    assert!(open(&d));
}

/// Every text box has a browser's menu: cut, copy, paste, select all. Esc closes only that.
#[test]
fn right_click_in_boxes() {
    let mut d = desk("boxmenu", |s| mails(s, 2), |_| {});
    d.write_to("ron@x.com", "Three small words");
    d.w.ctx.data_mut(|m| m.insert_temp(crate::sys::copied(), "from elsewhere\r\nand more".to_string()));
    let at = d.w.at("Three small words");
    d.w.right_click(at);
    d.w.run(0.4);
    d.w.shot("box-menu");
    d.w.key("Escape");
    d.w.run(1.2);
    assert_eq!((d.app().composes.len(), d.w.sees("Paste")), (1, false));
    d.from_menu(at, "Select all");
    d.from_menu(at, "Copy");
    assert_eq!((d.w.copied.as_str(), d.compose().subject.as_str()), ("Three small words", "Three small words"));
    // it's all still selected
    d.from_menu(at, "Cut");
    assert_eq!(d.compose().subject, "");
    d.w.write("Re");
    let at = d.w.at("Re");
    // (right of the text: the cursor goes to its end)
    d.from_menu(at + vec2(60.0, 0.0), "Paste");
    assert_eq!(d.compose().subject, "ReThree small words");
    // Ctrl+Z works there, too
    d.w.key("ctrl+Z");
    assert_eq!(d.compose().subject, "Re");
    // the search box, with what was copied elsewhere (one line)
    d.w.ctx.data_mut(|m| m.insert_temp(crate::sys::copied(), "from elsewhere\r\nand more".to_string()));
    let at = d.w.at("Search mail");
    d.from_menu(at, "Paste");
    assert!(d.w.sees("from elsewhere and more"), "{:?}", d.w.texts());
    // Esc leaves the box, the next one goes into the message, and the third would close that
    d.w.key("Escape");
    d.w.run(0.5);
    assert_eq!((d.app().writing(), d.w.ctx.text_edit_focused()), (None, false));
    d.w.key("Escape");
    d.w.run(0.5);
    assert!(d.app().writing().is_some());
    // a box in a menu of its own: the label's
    let id = d.compose().id;
    d.w.app.composes.retain(|c| c.id != id);
    d.w.run(0.5);
    d.check(&["Subject 1"]);
    let tool = d.tool(icon::LABEL);
    d.w.click(tool);
    d.w.run(0.4);
    let at = d.w.at("Label as:") + vec2(20.0, 30.0);
    d.w.right_click(at);
    d.w.run(0.4);
    d.w.shot("box-menu-in-menu");
    d.w.tap("Paste");
    d.w.run(1.2);
    assert_eq!(d.popup_kind(), "labels", "a click in the box's menu doesn't close the one it's in");
    assert!(d.w.texts().iter().any(|t| t.contains("from elsewhere and more")), "{:?}", d.w.texts());
    d.w.right_click(at);
    d.w.run(0.4);
    d.w.key("Escape");
    d.w.run(1.2);
    assert_eq!(d.popup_kind(), "labels");
}

/// A mail address on a web page or in a mail: a message to them, with all the link says.
#[test]
fn from_a_link() {
    let mut d = desk("mailto", |s| mails(s, 2), |s| s.undo_send = 0);
    let link = "mailto:ron@x.com?cc=noa@x.com&bcc=me%2Btoo@x.com&to=lior@x.com&subject=Hello%20there&body=First%20line%0D%0ASecond";
    d.w.app.acts.push(crate::app::Act::Link(link.into()));
    d.w.run(0.6);
    let c = d.compose();
    assert_eq!((who(&c.to), who(&c.cc), who(&c.bcc)), (vec!["ron@x.com".to_string(), "lior@x.com".into()], vec!["noa@x.com".to_string()], vec!["me+too@x.com".to_string()]));
    assert_eq!((c.subject.as_str(), c.body.as_str()), ("Hello there", "First line\nSecond"));
    // everything's there: the cursor is in the text
    assert_eq!(d.w.ctx.memory(|m| m.focused()), c.ui.body_id);
    d.w.shot("from-link");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent()[0].subject, "Hello there");
    // nobody in it: the cursor is in To
    d.w.app.acts.push(crate::app::Act::Link("mailto:?subject=Tell%20a%20friend".into()));
    d.w.run(0.6);
    d.w.write("noa@x.com\n");
    assert_eq!((d.to(), d.compose().subject.as_str()), (vec!["noa@x.com".to_string()], "Tell a friend"));
}

/// "From" with two accounts: the message goes out from the other one, and so do its drafts.
#[test]
fn from_another_account() {
    let (mut d, g2) = two_accounts("fromother", |s| mails(s, 2), |s| mails(s, 1), |s| {
        s.undo_send = 0;
        let work = s.accounts[1].email.clone();
        s.signature.insert(work, "Dana, Work Inc.".into());
    });
    d.write_to("ron@x.com", "From work");
    d.w.write("Hello");
    assert!(d.w.until(20.0, |a| a.composes[0].draft.exists()));
    d.calm();
    d.w.key("shift+Tab");
    d.w.run(0.2);
    d.w.tap("Dana Levi <dana.fromother@gmail.com>");
    d.w.run(0.4);
    d.w.shot("from-menu");
    d.w.tap("work.fromother@gmail.com");
    d.w.run(1.2);
    let c = d.compose();
    assert_eq!((c.from.email.as_str(), c.body.as_str()), ("work.fromother@gmail.com", "Hello\n\n-- \nDana, Work Inc."));
    assert!(d.w.sees("Dana at work <work.fromother@gmail.com>"));
    d.calm();
    assert!(d.w.until(20.0, |a| a.composes[0].draft.exists()));
    d.calm();
    let theirs = |g: &crate::fake::Fake| g.now().drafts.len();
    assert_eq!((theirs(&d.g), theirs(&g2)), (0, 1), "the draft moved along");
    d.w.key("ctrl+Enter");
    d.gone();
    let n = g2.now().sent().len();
    assert_eq!((d.sent().len(), n), (0, 1));
    let raw = String::from_utf8(g2.now().sent()[0].raw.clone()).unwrap();
    assert!(raw.contains("From: Dana at work <work.fromother@gmail.com>") || raw.contains("From: \"Dana at work\" <work.fromother@gmail.com>"), "{raw}");
    assert_eq!((theirs(&d.g), theirs(&g2)), (0, 0));
}

/// A reply's bars work on what's selected in it, like a new message's.
#[test]
fn looks_in_a_reply() {
    let mut d = desk("replylooks", |s| {
        s.mail_from("Ron <ron@x.com>", "Talk", "How are you?", None, &["INBOX"], 30);
    }, |s| s.undo_send = 0);
    d.open("Talk");
    d.w.press('r');
    d.w.run(0.8);
    d.w.write("very fine indeed");
    d.mark("fine");
    d.hit(icon::BOLD);
    assert_eq!(d.html(), "<div>very <b>fine</b> indeed</div>");
    d.hit(icon::LINK);
    d.w.run(0.4);
    d.w.shot("reply-link");
    d.w.write("x.org");
    d.w.key("Enter");
    d.w.run(1.2);
    assert_eq!(d.html(), "<div>very <b><a href=\"https://x.org\">fine</a></b> indeed</div>");
    let p = d.w.word("fine");
    d.w.click(p);
    d.w.run(0.3);
    d.w.tap("Remove");
    d.w.run(0.3);
    d.w.write("st");
    assert_eq!(d.compose().body.replace("st", ""), "very fine indeed");
    // a right click, and Esc: only the menu goes
    let p = d.w.word("very");
    d.w.right_click(p);
    d.w.run(0.4);
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(!d.w.sees("Paste without formatting") && d.app().writing().is_some());
    d.w.click_with(p, Modifiers::NONE);
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);
}
