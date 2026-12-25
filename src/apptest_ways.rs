//! More of the whole app against the stand-in (see apptest.rs): the ways to do a thing, by
//! keyboard (an English and a Hebrew one), by dragging and through the menus.

use crate::app::Popup;
use crate::apptest::{Desk, desk, mails};
use crate::fake::State;
use crate::mail::Folder;
use crate::model::*;
use egui::{Event, Key, Modifiers, Pos2, vec2};

/// "Talk": three messages, a day old and older.
fn talk(s: &mut State) {
    let m = s.mail_from("Ron <ron@x.com>", "Talk", "one", None, &["INBOX"], 4000);
    s.mail_from("Noa <noa@x.com>", "Re: Talk", "two", Some(&m.thread), &["INBOX"], 3000);
    s.mail_from("Ron <ron@x.com>", "Re: Talk", "three", Some(&m.thread), &["INBOX"], 2000);
}

impl Desk {
    /// A key of a Hebrew keyboard: where it is on an English one, and what it types.
    fn hebrew_key(&mut self, at: Key, shift: bool, types: &str) {
        let modifiers = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
        // (a sign has a key of its own name, a Hebrew letter doesn't)
        let key = Key::from_name(types).unwrap_or(at);
        self.w.frame(vec![
            Event::Key { key, physical_key: Some(at), pressed: true, repeat: false, modifiers },
            Event::Text(types.into()),
            Event::Key { key, physical_key: Some(at), pressed: false, repeat: false, modifiers },
        ]);
        self.w.frame(vec![]);
    }

    /// The first message in Gmail with this text.
    fn message(&self, text: &str) -> crate::fake::Msg {
        self.g.now().mail.iter().find(|m| m.read().text.as_deref().is_some_and(|t| t.trim() == text)).cloned().unwrap_or_else(|| panic!("no mail says {text:?}"))
    }

    pub(crate) fn open(&mut self, subject: &str) {
        self.w.tap(subject);
        assert!(self.w.until(10.0, |a| a.shown_now().is_some()), "{subject:?} doesn't open");
        self.calm();
    }

    /// Picks `item` from the ⋮ menu of the open message that says `text`.
    pub(crate) fn message_menu(&mut self, text: &str, item: &str) {
        let y = self.w.at(text).y;
        let menu = self.w.seen().into_iter().filter(|t| t.0 == crate::theme::icon::MORE_V && t.1.left() > 1200.0 && t.1.top() > 130.0 && t.1.top() < y).next_back();
        self.w.click(menu.expect("a message with a menu").1.center());
        self.w.run(0.3);
        self.w.tap(item);
    }

    fn in_search(&self) -> bool {
        self.w.ctx.memory(|m| m.has_focus(egui::Id::new("search_box")))
    }
}

#[test]
fn shortcuts_on_a_hebrew_keyboard() {
    crate::sys::HEBREW.set(true);
    let mut d = desk(
        "hebrew",
        |s| {
            mails(s, 5);
            talk(s);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    // the search
    d.hebrew_key(Key::Slash, false, ".");
    assert!(d.in_search());
    d.w.key("Escape");
    assert!(!d.in_search() && d.app().search.is_empty(), "{:?}", d.app().search);
    // letters: down, down, open
    d.hebrew_key(Key::J, false, "ח");
    d.hebrew_key(Key::J, false, "ח");
    assert_eq!(d.app().cursor, Some(1));
    d.open("Talk");
    assert_eq!(d.app().expanded.len(), 1);
    d.hebrew_key(Key::Semicolon, false, "ף");
    assert_eq!(d.app().expanded.len(), 3);
    d.hebrew_key(Key::Semicolon, true, ":");
    assert_eq!(d.app().expanded.len(), 1);
    // archived, and on to the newer one (its [ key types the other bracket)
    d.hebrew_key(Key::OpenBracket, false, "]");
    d.calm();
    assert_eq!(d.labels("Talk"), "||");
    assert_eq!(d.app().shown_now().map(|t| t.subject.clone()).as_deref(), Some("Subject 4"));
    d.hebrew_key(Key::CloseBracket, false, "[");
    d.calm();
    assert_eq!(d.labels("Subject 4"), "");
    // (it was the oldest one: back to the list)
    assert!(d.app().open.is_none());
    // the toolbar, its menu, and the tabs of the inbox
    d.w.app.cursor = Some(1);
    d.hebrew_key(Key::X, false, "ס");
    assert_eq!(d.app().selected.len(), 1);
    d.hebrew_key(Key::Period, false, "ץ");
    d.w.run(0.3);
    assert!(egui::Popup::is_any_open(&d.w.ctx) && d.w.sees("Mark as important"), "{:?}", d.w.texts());
    d.w.key("Escape");
    d.w.run(0.3);
    d.hebrew_key(Key::Comma, false, "ת");
    assert!(d.w.ctx.memory(|m| m.focused()).is_some());
    d.w.key("Enter");
    d.w.run(0.2);
    assert_eq!(d.app().selected.len(), 0, "the first button of the toolbar: the checkbox");
    d.w.key("Escape");
    let me = d.me.clone();
    d.w.app.s.no_tabs.insert(me, false);
    d.w.run(0.2);
    d.hebrew_key(Key::Backtick, false, ";");
    d.calm();
    assert_eq!(d.app().folder, Folder::Tab(CAT_PROMOTIONS.into()));
    d.hebrew_key(Key::Backtick, true, "~");
    d.calm();
    assert_eq!(d.app().folder, Folder::Inbox);
    d.hebrew_key(Key::Slash, true, "?");
    assert!(matches!(d.app().popup, Some(Popup::Help)));
}

#[test]
fn going_places_by_keyboard() {
    let mut d = desk(
        "places",
        |s| {
            mails(s, 70);
            talk(s);
        },
        |_| {},
    );
    let go = |d: &mut Desk, k: char| {
        d.w.press('g');
        d.w.press(k);
        d.w.run(0.1);
        d.calm();
        d.app().folder.clone()
    };
    let label = |l: &str| Folder::Label(l.into());
    assert_eq!(go(&mut d, 'i'), Folder::Inbox);
    assert_eq!(go(&mut d, 's'), label(STARRED));
    assert_eq!(go(&mut d, 'b'), label(SNOOZED));
    assert_eq!(go(&mut d, 't'), label(SENT));
    assert_eq!(go(&mut d, 'd'), label(DRAFT));
    assert_eq!(go(&mut d, 'a'), Folder::All);
    // the pages
    assert_eq!((d.rows().len(), d.rows()[0].as_str()), (50, "Subject 0"));
    go(&mut d, 'n');
    assert_eq!((d.rows().len(), d.rows()[0].as_str()), (21, "Subject 50"));
    go(&mut d, 'n');
    assert_eq!(d.rows()[0], "Subject 50", "there's no third one");
    go(&mut d, 'p');
    assert_eq!(d.rows()[0], "Subject 0");
    // a label by its name
    go(&mut d, 'l');
    assert!(d.in_search());
    assert_eq!(d.app().search, "label:");
    d.w.write("x");
    assert_eq!(d.app().search, "label:x", "the cursor is behind it");
    d.w.key("Escape");

    // a conversation, answered in a window of its own
    d.go(Folder::Inbox);
    go(&mut d, 'n');
    d.w.key("End");
    d.w.run(0.5);
    d.open("Talk");
    let ids = d.app().shown_messages();
    d.w.key("shift+A");
    d.w.run(0.3);
    assert_eq!((d.compose().inline, d.compose().answers.as_str(), d.compose().to.list[0].email.as_str()), (false, ids[2].as_str(), "ron@x.com"));
    d.w.key("Escape");
    d.w.run(0.5);
    assert!(d.app().composes.is_empty());
    // unread from the second message on
    d.w.press('p');
    d.w.press('p');
    d.w.run(0.3);
    assert_eq!(d.app().msg_focus, Some(0));
    d.w.press('n');
    d.w.frame(vec![Event::Text("_".into())]);
    d.w.run(0.2);
    d.calm();
    assert!(d.app().open.is_none());
    let unread: Vec<bool> = ["one", "two", "three"].iter().map(|t| d.message(t).labels.iter().any(|l| l == UNREAD)).collect();
    assert_eq!(unread, [false, true, true]);
    assert!(d.row("Talk").unwrap().unread());
}

#[test]
fn dragged_to_the_left() {
    let mut d = desk(
        "drag",
        |s| {
            mails(s, 6);
            talk(s);
            s.labels.push(serde_json::json!({ "id": "Label_5", "name": "Work", "type": "user" }));
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    let to = |d: &mut Desk, row: &str, place: &str| {
        let a = d.w.at(row);
        d.w.drag_onto(a, place);
        d.w.run(0.1);
        d.calm();
        d.w.toast()
    };
    // only the last message gets the star
    to(&mut d, "Talk", "Starred");
    let stars: Vec<bool> = ["one", "two", "three"].iter().map(|t| d.message(t).labels.iter().any(|l| l == STARRED)).collect();
    assert_eq!(stars, [false, false, true]);
    assert!(d.row("Talk").unwrap().starred());
    // a label takes it out of the inbox
    // (passing over "More" doesn't open it)
    let (row, work) = (d.w.at("Person 1"), d.w.at("Work"));
    d.w.drag(row, work);
    d.w.run(0.1);
    d.calm();
    assert_eq!(d.w.said(), "Conversation moved to \"Work\".");
    assert_eq!((d.labels("Subject 1").as_str(), d.rows().contains(&"Subject 1".to_string())), ("Label_5", false));
    d.w.tap("Undo");
    d.calm();
    assert_eq!(d.labels("Subject 1"), "INBOX");
    // three selected ones go together
    for s in ["Subject 2", "Subject 3", "Subject 4"] {
        let p = Pos2::new(280.0, d.w.at(s).y);
        d.w.click(p);
    }
    assert_eq!(d.app().selected.len(), 3);
    assert_eq!(to(&mut d, "Subject 3", "Trash"), "3 conversations moved to Trash.");
    assert_eq!((d.labels("Subject 2").as_str(), d.labels("Subject 4").as_str(), d.rows().len()), ("TRASH", "TRASH", 4));
    // out of the trash again
    d.go(Folder::Label(TRASH.into()));
    to(&mut d, "Subject 3", "Inbox");
    assert_eq!((d.labels("Subject 3").as_str(), d.rows().len()), ("INBOX,UNREAD", 2));
    assert!(!d.app().nav_more, "it closes again");
    // let go somewhere else: nothing happens
    d.go(Folder::Inbox);
    let a = d.w.at("Subject 0");
    d.w.drag(a, a + vec2(100.0, 200.0));
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.labels("Subject 0").as_str(), d.app().open.is_none(), d.app().dragging.is_none()), ("INBOX,UNREAD", true, true));
}

/// Deleted messages are only shown in the trash, or when asked for.
#[test]
fn deleted_messages_of_a_conversation() {
    let mut d = desk(
        "binned",
        |s| {
            mails(s, 3);
            talk(s);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    d.open("Talk");
    // the last one, by its menu
    d.message_menu("three", "Delete this message");
    d.w.run(0.3);
    assert_eq!((d.w.toast().as_str(), d.app().shown_messages().len()), ("Message moved to Trash.", 2));
    d.calm();
    assert!(d.message("three").labels.iter().any(|l| l == TRASH) && !d.message("two").labels.iter().any(|l| l == TRASH));
    assert!(d.w.sees("1 deleted message in this conversation."));
    d.w.shot("deleted-1");
    d.w.tap("View message");
    d.w.run(0.3);
    assert_eq!(d.app().shown_messages().len(), 3);
    assert!(d.w.sees("This message is in the trash.") && d.w.sees("three"));
    d.w.shot("deleted-2");
    // in the list it's a conversation of two, with the text of the second
    d.w.press('u');
    d.w.run(0.3);
    assert!(d.w.sees("Ron, Noa 2") && d.w.sees("Talk - two"), "{:?}", d.w.texts());
    // and in the trash there's the third one
    d.go(Folder::Label(TRASH.into()));
    assert!(d.w.sees("Talk - three"), "{:?}", d.w.texts());
    d.open("Talk");
    assert_eq!(d.app().shown_messages().len(), 1);
    assert!(d.w.sees("2 messages in this conversation aren't in the trash."), "{:?}", d.w.texts());
    d.w.shot("deleted-3");
    d.w.press('u');
    // back out of it, from the conversation
    d.go(Folder::Inbox);
    d.open("Talk");
    d.w.tap("View message");
    d.w.run(0.3);
    d.w.tap("Restore message");
    d.w.run(0.3);
    d.calm();
    assert!(!d.w.sees("deleted message"));
    assert_eq!(d.message("three").labels, ["INBOX"], "where the others are");
    // "Undo" does that too
    d.message_menu("three", "Delete this message");
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.message("three").labels, ["TRASH"]);
    d.w.tap("Undo");
    d.calm();
    assert_eq!((d.message("three").labels.join(","), d.app().shown_messages().len()), ("INBOX".to_string(), 3));
    d.w.press('u');
    d.w.run(0.3);
    d.open("Talk");
    // deleted elsewhere, and then for good
    let id = d.message("one").id;
    d.g.now().relabel(&id, &["TRASH"], &["INBOX"]);
    d.w.until_seen(10.0, "1 deleted message in this conversation.");
    d.calm();
    d.w.tap("delete forever");
    d.w.run(0.3);
    d.w.tap("Delete forever");
    d.w.run(0.2);
    d.calm();
    assert_eq!((d.g.now().mail.iter().filter(|m| m.id == id).count(), d.app().shown_messages().len()), (0, 2));
    assert!(!d.w.sees("deleted message"));
}

#[test]
fn a_list_says_why_it_waits() {
    let mut d = desk("held", |s| mails(s, 3), |_| {});
    d.w.app.accts[0].api.as_ref().unwrap().hold(20);
    d.w.run(0.2);
    assert!(!d.w.sees("in a minute"), "nothing is being loaded");
    d.w.app.accts[0].lists.get_mut(&Folder::All).unwrap().loading = true;
    d.w.run(0.2);
    assert!(d.w.sees("Gmail lets an app read only so much mail in a minute. The list goes on in 20 seconds."), "{:?}", d.w.texts());
    d.w.shot("held");
    d.w.app.accts[0].lists.get_mut(&Folder::All).unwrap().loading = false;
    // folders with nothing in them
    for (f, text) in [(DRAFT, "You don't have any saved drafts."), (SENT, "No sent messages!"), (SNOOZED, "No snoozed conversations."), (SCHEDULED, "No scheduled messages."), (SPAM, "Hooray, no spam here!"), (TRASH, "No conversations in Trash.")] {
        d.go(Folder::Label(f.into()));
        assert!(d.w.sees(text), "{f}: {:?}", d.w.texts());
    }
}

/// Answers begun, changed, discarded and sent on another device.
#[test]
fn drafts_of_another_device() {
    let mut d = desk(
        "phone",
        |s| {
            mails(s, 3);
            talk(s);
        },
        |_| {},
    );
    let me = d.me.clone();
    let draft = |d: &Desk, thread: &str, text: &str| {
        let raw = format!("From: <{me}>\r\nTo: <ron@x.com>\r\nSubject: Re: Talk\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}");
        d.g.now().draft(&raw, thread)
    };
    let thread = d.row("Talk").unwrap().id;
    let first = draft(&d, &thread, "from the phone");
    d.w.until(10.0, |a| a.list().is_some_and(|l| l.threads[0].messages.len() == 4));
    d.calm();
    // it's open in its conversation
    d.open("Talk");
    assert_eq!((d.app().composes.len(), d.compose().body.as_str(), d.compose().inline), (1, "from the phone", true));
    // discarded on the phone: gone here too
    d.g.now().delete(&first);
    assert!(d.w.until(10.0, |a| a.composes.is_empty()), "it's still open");
    d.calm();
    // another one, while the conversation is on screen: it's listed, and opens with a click
    draft(&d, &thread, "second thoughts");
    d.w.until_seen(10.0, "second thoughts");
    d.calm();
    assert!(d.app().composes.is_empty() && d.w.sees("Draft"));
    d.w.shot("phone-draft");
    d.w.tap("second thoughts");
    d.w.run(0.5);
    assert_eq!((d.app().composes.len(), d.compose().body.as_str(), d.compose().inline), (1, "second thoughts", true));
    // one that's being written on isn't taken away
    d.w.write("But ");
    assert_eq!(d.compose().body, "But second thoughts");
    let id = d.compose().draft.get().unwrap().msg;
    d.g.now().delete(&id);
    d.w.run(12.0);
    d.calm();
    assert_eq!(d.compose().body, "But second thoughts");
    assert_eq!(d.drafts(), [("Re: Talk".to_string(), "But second thoughts".to_string())]);
}

/// A mail with another mail in it, and one that says a mail didn't arrive.
#[test]
fn mails_in_mails() {
    let inner = "From: Noa <noa@x.com>\r\nTo: <ron@x.com>\r\nSubject: =?UTF-8?B?16nXnNeV150=?= there\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"in\"\r\n\r\n--in\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe inner text.\r\n--in\r\nContent-Type: application/pdf; name=\"inner.pdf\"\r\nContent-Disposition: attachment; filename=\"inner.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nSGk=\r\n--in--\r\n";
    let outer = format!("From: Ron <ron@x.com>\r\nTo: <dana@x.com>\r\nSubject: See this\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"out\"\r\n\r\n--out\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe outer text.\r\n--out\r\nContent-Type: message/rfc822; name=\"first.eml\"\r\nContent-Disposition: attachment; filename=\"first.eml\"\r\n\r\n{inner}\r\n--out\r\nContent-Type: message/rfc822\r\n\r\n{inner}\r\n--out--\r\n");
    let bounce = "From: Mail Delivery Subsystem <mailer-daemon@x.com>\r\nSubject: Delivery Status Notification (Failure)\r\nMIME-Version: 1.0\r\nContent-Type: multipart/report; boundary=\"rep\"; report-type=delivery-status\r\n\r\n--rep\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nAddress not found.\r\n--rep\r\nContent-Type: message/delivery-status\r\n\r\nReporting-MTA: dns; x.com\r\n--rep\r\nContent-Type: text/rfc822-headers\r\n\r\nSubject: What I sent\r\n--rep--\r\n";
    let mut d = desk(
        "inmails",
        |s| {
            s.put(&outer, None, &["INBOX"], 1_798_000_000_000);
            s.put(bounce, None, &["INBOX"], 1_798_000_060_000);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    let see = d.g.now().mail.iter().find(|m| m.read().subject == "See this").unwrap().read();
    assert_eq!(see.text.as_deref().map(str::trim), Some("The outer text."));
    assert_eq!(see.attachments.iter().map(|a| (a.filename.as_str(), a.mime.as_str(), a.size)).collect::<Vec<_>>(), [("first.eml", "message/rfc822", inner.len() as u64), ("שלום there.eml", "message/rfc822", inner.len() as u64)]);
    let fail = d.g.now().mail.iter().find(|m| m.read().subject.starts_with("Delivery")).unwrap().read();
    assert_eq!((fail.text.as_deref().map(str::trim), fail.attachments.len()), (Some("Address not found."), 0));
    // the attached one's bytes are the mail
    let got = d.app().accts[0].api.as_ref().unwrap().attachment(&see.id, &see.attachments[1].id).unwrap();
    assert_eq!(String::from_utf8(got).unwrap(), inner);
    d.open("See this");
    assert!(d.w.sees("The outer text.") && !d.w.sees("The inner text."), "{:?}", d.w.texts());
    d.w.shot("eml");
}

#[test]
fn forwarded_as_attachment() {
    let mut d = desk(
        "eml",
        |s| {
            mails(s, 3);
            talk(s);
            s.mail_with("Ron <ron@x.com>", "תוכנית: the plan", &[("application/pdf", "plan.pdf", b"%PDF-1.4 plan")], &["INBOX"], 5);
        },
        |_| {},
    );
    d.go(Folder::Inbox);
    // two conversations, from the menu of one of them
    for s in ["Talk", "the plan"] {
        let y = d.w.at(s).y;
        d.w.click(egui::pos2(280.0, y));
        d.w.run(0.2);
    }
    assert_eq!(d.app().selected.len(), 2);
    let p = d.w.at("Talk");
    d.w.right_click(p);
    d.w.run(0.4);
    d.w.shot("row-menu-two");
    assert!(!d.w.sees("Reply to all"), "that's for one");
    d.w.tap("Forward as attachment");
    d.w.run(0.3);
    assert!(d.w.until(30.0, |a| a.composes.last().is_some_and(|c| c.files.iter().all(|f| f.from.is_none()))), "they don't arrive");
    d.calm();
    let c = d.compose();
    let names: Vec<&str> = c.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["תוכנית_ the plan.eml", "Talk.eml", "Talk.eml", "Talk.eml"]);
    assert!(c.files.iter().all(|f| f.from.is_none() && f.size > 50), "they're not here yet");
    assert_eq!((c.subject.as_str(), d.app().selected.len()), ("", 0));
    d.w.shot("eml-compose");
    let was: Vec<Vec<u8>> = ["the plan", "one", "two", "three"].iter().map(|t| d.g.now().mail.iter().find(|m| m.read().subject.contains(t) || m.read().text.as_deref().is_some_and(|x| x.trim() == *t)).unwrap().raw.clone()).collect();
    d.w.write("noa@x.com");
    d.w.key("Enter");
    d.w.key("Tab");
    d.w.write("Three mails");
    d.w.key("ctrl+Enter");
    d.gone();
    let sent = d.sent();
    assert_eq!((sent.len(), sent[0].subject.as_str(), sent[0].attachments.len()), (1, "Three mails", 4));
    let raw = String::from_utf8(d.g.now().sent()[0].raw.clone()).unwrap();
    // each of them just as it was, and not encoded
    assert_eq!(raw.matches("Content-Type: message/rfc822").count(), 4);
    for w in was {
        assert!(raw.contains(std::str::from_utf8(&w).unwrap()), "a mail has changed on its way");
    }
}

#[test]
fn drafts_thrown_away_from_the_list() {
    let mut d = desk(
        "sweep",
        |s| {
            mails(s, 2);
            talk(s);
        },
        |_| {},
    );
    let me = d.me.clone();
    let thread = d.row("Talk").unwrap().id;
    d.g.now().draft(&format!("From: <{me}>\r\nTo: <ron@x.com>\r\nSubject: Re: Talk\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nhalf an answer"), &thread);
    d.g.now().draft(&format!("From: <{me}>\r\nTo: <ron@x.com>\r\nSubject: New thing\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nhalf a mail"), "");
    d.go(Folder::Label(DRAFT.into()));
    d.w.key("F5");
    d.calm();
    let mut rows = d.rows();
    rows.sort();
    assert_eq!(rows, ["New thing", "Talk"]);
    // (the row that's asked is the one that knows of the draft, whatever other lists say)
    let old = d.app().accts[0].lists.iter().find(|(f, _)| **f != Folder::Label(DRAFT.into())).map(|(_, l)| l.threads.iter().find(|t| t.id == thread).unwrap().history_id);
    assert!(d.app().accts[0].row(&thread).unwrap().history_id >= old.unwrap());
    assert_eq!(d.app().accts[0].row(&thread).unwrap().messages.len(), 4);
    // both of them checked: no "Delete", which would take the conversation with it
    d.w.click(egui::pos2(280.0, 90.0));
    d.w.run(0.3);
    assert!(d.w.sees("Discard drafts") && !d.w.seen().iter().any(|t| t.0 == crate::theme::icon::ARCHIVE));
    d.w.shot("drafts-toolbar");
    d.w.tap("Discard drafts");
    d.w.run(0.3);
    assert_eq!((d.w.toast().as_str(), d.rows().len()), ("2 drafts discarded", 0));
    d.calm();
    assert_eq!(d.rows().len(), 0, "they're back");
    assert_eq!(d.labels("Talk"), "INBOX|INBOX|INBOX|DRAFT,TRASH");
    // and back
    d.w.tap("Undo");
    d.w.run(0.3);
    d.calm();
    let mut rows = d.rows();
    rows.sort();
    assert_eq!(rows, ["New thing", "Talk"]);
    assert_eq!(d.labels("Talk"), "INBOX|INBOX|INBOX|DRAFT");
    d.w.click(egui::pos2(280.0, 90.0));
    d.w.run(0.3);
    d.w.tap("Discard drafts");
    d.w.run(0.3);
    d.calm();
    d.go(Folder::Inbox);
    assert!(d.w.sees("Talk - three") && !d.w.texts().iter().any(|t| t.ends_with("Draft")), "{:?}", d.w.texts());
    d.open("Talk");
    assert!(!d.w.sees("deleted message"), "{:?}", d.w.texts());
    assert!(d.app().composes.is_empty());
    d.w.press('u');
    // one that's open closes with it
    d.g.now().draft(&format!("From: <{me}>\r\nTo: <ron@x.com>\r\nSubject: Another\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nmore of it"), "");
    d.go(Folder::Label(DRAFT.into()));
    d.w.key("F5");
    d.calm();
    d.w.tap("Another");
    assert!(d.w.until(10.0, |a| !a.composes.is_empty()));
    d.calm();
    assert_eq!(d.compose().body, "more of it");
    d.w.app.cursor = Some(0);
    d.w.app.acts.push(crate::app::Act::Trash(vec![d.row("Another").unwrap().id]));
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.app().composes.len(), d.w.said(), d.rows().len()), (0, "Draft discarded", 0));
}

/// Hebrew in mails that ask for a font without Hebrew letters, with signs and emoji in it: in the
/// list, in the open mail and in the box where one writes.
#[test]
fn hebrew_in_any_font() {
    let line = "שלום לכולם! 🎉 המבצע (עד 50%) מתחיל היום → לפרטים";
    let mut d = desk("hebrew", |s| {
        let fonts = ["Georgia", "Verdana", "Trebuchet MS", "Calibri", "Consolas", "Comic Sans MS", "Garamond", "Courier New", "Tahoma", "Times New Roman", "Arial Narrow"];
        let body: String = fonts.iter().map(|f| format!("<p dir=\"rtl\" style=\"font-family:'{f}';font-size:18px\">{f}: {line} <b>ארה״ב ✓ ישראל</b></p>")).collect();
        s.put(&format!("From: \"רון 🎉 לוי\" <ron@x.com>\r\nTo: dana.hebrew@gmail.com\r\nSubject: {line}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<div>{body}<p>Hello שלום 🎉 עולם (yes)!</p></div>"), None, &["INBOX"], crate::outbox::now_ms() - 60_000);
    }, |_| {});
    d.go(Folder::Inbox);
    d.w.shot("hebrew-list");
    d.w.tap("לפרטים");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.calm();
    d.w.shot("hebrew-mail");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("היי רון 🎉 מגיע (בשעה 8) → נתראה ✓ בכיף");
    d.w.run(0.3);
    d.w.shot("hebrew-reply");
}
