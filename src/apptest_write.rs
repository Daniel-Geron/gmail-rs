//! Writing with the whole app (see apptest.rs): several messages at once, by keyboard only, and
//! what's asked before one goes out.

use crate::app::Act;
use crate::apptest::{Desk, desk, mails};
use crate::compose::People;
use crate::fake::{State, Trouble};
use crate::mail::Folder;
use crate::theme::icon;
use egui::{Event, pos2, vec2};

fn who(p: &People) -> Vec<String> {
    p.list.iter().map(|a| a.full()).collect()
}

impl Desk {
    /// The buttons at the top right of the message at the right: 0 closes it, 1 full screen,
    /// 2 minimizes it.
    fn bar_button(&mut self, k: usize) {
        self.w.click(pos2(1362.0 - 28.0 * k as f32, 342.0));
        self.w.run(0.4);
    }

    fn focused(&self) -> Option<egui::Id> {
        self.w.ctx.memory(|m| m.focused())
    }
}

/// While a draft is saved again and again, its row in the list stays where it is.
#[test]
fn the_row_of_a_draft() {
    let mut d = desk("draftrow", |s| mails(s, 5), |_| {});
    d.write_to("ron@x.com", "Plans");
    d.w.write("one");
    let row = |d: &Desk| d.w.texts().into_iter().find(|t| t.starts_with("Plans - "));
    assert!(d.w.until(20.0, |a| a.list().is_some_and(|l| l.threads.len() == 6)), "it never came: {:?}", d.w.texts());
    d.calm();
    assert_eq!(row(&d).as_deref(), Some("Plans - one"));
    let mut was = "Plans - one".to_string();
    for (more, late) in [(" two", 0), (" three", 700)] {
        // (the answers take a moment; and Gmail's news of the saved draft may be here before the
        // answer to saving it)
        d.g.now().lag = std::time::Duration::from_millis(150);
        d.g.trouble("/session/", &[Trouble::Late(late)]);
        d.w.write(more);
        let will = was.clone() + more;
        let mut seen = vec![];
        let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while seen.last() != Some(&will) {
            d.w.run(0.0);
            if late > 0 {
                d.w.app.look(0);
            }
            let now = row(&d).unwrap_or_default();
            if seen.last() != Some(&now) {
                seen.push(now);
            }
            assert!(std::time::Instant::now() < end, "{seen:?}");
        }
        assert_eq!(seen, [was, will.clone()]);
        d.g.now().lag = Default::default();
        d.calm();
        was = will;
    }
}

/// Two and more windows: each keeps its own, and what's typed goes to the one in front.
#[test]
fn several_windows() {
    let mut d = desk("windows", |s| mails(s, 5), |s| s.undo_send = 0);
    d.write_to("ron@x.com", "One");
    d.w.write("first text");
    // Compose again, by mouse
    d.w.tap("Compose");
    d.w.run(0.6);
    d.w.write("noa@x.com\n");
    d.w.key("Tab");
    d.w.write("Two");
    d.w.key("Tab");
    d.w.write("second text");
    let bodies = |d: &Desk| d.app().composes.iter().map(|c| (c.subject.clone(), c.body.clone())).collect::<Vec<_>>();
    let both = [("One".to_string(), "first text".to_string()), ("Two".into(), "second text".into())];
    assert_eq!(bodies(&d), both);
    d.w.shot("two-windows");
    // the one at the right is the first
    let (one, two) = (d.w.at("first text"), d.w.at("second text"));
    assert!(one.x > two.x + 300.0, "{one:?} {two:?}");
    // a click into the first text, and on with that one
    d.w.click(one + vec2(0.0, 1.0));
    d.w.key("End");
    d.w.write("!");
    assert_eq!((d.app().composes[0].body.as_str(), d.app().composes[1].body.as_str()), ("first text!", "second text"));
    // minimized: only its title is left, and the letters are shortcuts again
    d.bar_button(2);
    assert!(d.app().composes[0].minimized && !d.w.sees("first text!") && d.w.sees("One"));
    d.w.shot("one-minimized");
    // a click on its title brings it back, with the cursor in the text
    d.w.tap("One");
    d.w.run(0.4);
    assert!(!d.app().composes[0].minimized && d.w.sees("first text!"));
    d.w.write("?");
    assert!(d.app().composes[0].body.contains('?'), "{:?}", d.app().composes[0].body);
    // full screen and back
    d.bar_button(1);
    assert!(d.app().composes[0].maximized);
    d.w.write(".");
    d.w.shot("full-screen");
    assert!(d.app().composes[0].body.contains('.'));
    d.w.click(pos2(20.0, 400.0));
    d.w.run(0.4);
    assert!(!d.app().composes[0].maximized, "a click beside it is the way back");
    // a third: there's room for two, the one not used for longest is in the list
    d.w.tap("Compose");
    d.w.run(0.6);
    d.w.write("lior@x.com\n");
    assert_eq!(d.app().composes.len(), 3);
    let window = |d: &Desk| d.w.texts().iter().any(|t| t == "second text");
    assert!(!window(&d));
    // (saved when nothing was changed for a moment)
    d.w.until_seen(20.0, "One - first text!");
    d.w.shot("three-windows");
    let more = d.w.seen().into_iter().find(|t| t.0 == icon::CHAT && t.1.top() > 800.0).expect("the others").1.center();
    d.w.click(more);
    d.w.run(0.4);
    d.w.tap("Two");
    d.w.run(0.4);
    assert!(window(&d));
    // Esc closes the one in front and keeps it in Drafts; the others stay
    d.w.write(" more");
    d.w.key("Escape");
    d.w.run(1.0);
    d.calm();
    assert_eq!(d.app().composes.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["One", ""]);
    let two = d.drafts().into_iter().find(|x| x.0 == "Two").expect("in Drafts");
    assert!(two.1.contains("second text") && two.1.contains("more"), "{two:?}");
    // sending one leaves the other alone
    let one = d.w.at("first text");
    d.w.click(one);
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!((d.sent().len(), d.app().composes.len()), (1, 1));
    assert_eq!(d.sent()[0].subject, "One");
    assert_eq!(who(&d.app().composes[0].to), ["lior@x.com"]);
}

/// From one box to the next without the mouse, like in Gmail: To, Subject, the text, Send.
#[test]
fn from_box_to_box() {
    let mut d = desk("boxes", |s| mails(s, 3), |s| s.undo_send = 0);
    d.w.press('c');
    d.w.run(0.6);
    d.w.write("ron@x.com\n");
    d.w.key("Tab");
    assert_eq!(d.focused(), d.compose().ui.subject_id);
    d.w.write("By keys");
    d.w.key("Tab");
    assert_eq!(d.focused(), d.compose().ui.body_id);
    d.w.write("one\n\ttwo");
    d.w.key("Tab");
    assert_eq!(d.focused(), d.compose().ui.send_id, "after the text comes Send: {:?}", d.compose().body);
    d.w.key("shift+Tab");
    assert_eq!(d.focused(), d.compose().ui.body_id);
    d.w.key("shift+Tab");
    assert_eq!(d.focused(), d.compose().ui.subject_id);
    d.w.key("shift+Tab");
    d.w.run(0.2);
    // back in To; Ctrl+Shift+C and B open the other two
    d.w.write("noa@x.com\n");
    assert_eq!(who(&d.compose().to), ["ron@x.com", "noa@x.com"]);
    d.w.key("ctrl+shift+C");
    d.w.run(0.2);
    d.w.write("cc@x.com\n");
    d.w.key("ctrl+shift+B");
    d.w.run(0.2);
    d.w.write("hidden@x.com");
    // left half typed: it counts all the same
    d.w.key("Tab");
    assert_eq!((who(&d.compose().cc), who(&d.compose().bcc)), (vec!["cc@x.com".to_string()], vec!["hidden@x.com".to_string()]));
    d.w.key("Tab");
    d.w.key("Tab");
    assert_eq!(d.focused(), d.compose().ui.send_id);
    d.w.key("Enter");
    d.gone();
    let m = &d.sent()[0];
    assert_eq!((m.to.len(), m.cc.len(), m.subject.as_str()), (2, 1, "By keys"));
    let raw = String::from_utf8(d.g.now().sent()[0].raw.clone()).unwrap();
    assert!(raw.contains("hidden@x.com"), "Gmail takes the Bcc from the mail itself");
}

/// The questions before a message goes out, and the ones that aren't asked.
#[test]
fn questions_before_sending() {
    let mut d = desk("questions", |s| mails(s, 3), |s| s.undo_send = 0);
    // nobody to send it to
    d.w.press('c');
    d.w.run(0.6);
    d.w.key("Tab");
    d.w.write("Nobody");
    d.w.key("ctrl+Enter");
    d.w.run(0.4);
    assert!(d.w.sees("Please specify at least one recipient."), "{:?}", d.w.texts());
    d.w.shot("no-recipient");
    d.w.key("Enter");
    d.w.run(0.4);
    // the cursor waits in To
    d.w.write("ron");
    d.w.key("ctrl+Enter");
    d.w.run(0.4);
    assert!(d.w.sees("\"ron\"") || d.w.texts().iter().any(|t| t.contains("ron") && t.contains("not recognized")), "{:?}", d.w.texts());
    d.w.shot("bad-recipient");
    d.w.key("Escape");
    d.w.run(0.4);
    assert!(d.sent().is_empty() && d.app().composes.len() == 1);
    // the wrong one is put right (Backspace marks it, and takes it out)
    d.w.key("Backspace");
    d.w.key("Backspace");
    d.w.write("ron@x.com\n");
    assert_eq!(who(&d.compose().to), ["ron@x.com"]);
    // something is said to be attached, but nothing is
    let body = d.w.ctx.memory(|_| d.compose().ui.body_id);
    d.w.key("Tab");
    d.w.key("Tab");
    assert_eq!(d.focused(), body);
    d.w.write("See the attached file.");
    d.w.key("ctrl+Enter");
    d.w.run(0.4);
    assert!(d.w.sees("It seems like you forgot to attach a file."), "{:?}", d.w.texts());
    d.w.shot("forgot-file");
    d.w.tap("Cancel");
    d.w.run(0.4);
    assert!(d.sent().is_empty() && d.focused() == d.compose().ui.body_id);
    // with a file nothing is asked
    let (id, f) = (d.compose().id, d.file("a.txt", b"text"));
    d.w.app.attach(id, vec![f], false);
    assert!(d.w.until(10.0, |a| a.composes[0].files.len() == 1));
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);
    // empty: asked once, and it goes when that's what's wanted
    d.w.press('c');
    d.w.run(0.6);
    d.w.write("ron@x.com\n");
    d.w.key("ctrl+Enter");
    d.w.run(0.4);
    assert!(d.w.sees("Send this message without a subject or text in the body?"));
    d.w.key("Enter");
    d.gone();
    assert_eq!(d.sent().len(), 2);
    assert!(d.app().composes.is_empty() && d.app().store.keys().is_empty());
}

/// With a lot of files the way to send it stays where it is.
#[test]
fn many_files() {
    let mut d = desk("files", |s| mails(s, 3), |s| s.undo_send = 0);
    let id = d.write_to("ron@x.com", "Files");
    let send = d.w.at("Send");
    let all: Vec<_> = (0..14).map(|k| d.file(&format!("file number {k}.bin"), &vec![k as u8; 5000 * (k + 1)])).collect();
    d.w.app.attach(id, all, false);
    assert!(d.w.until(10.0, |a| a.composes[0].files.len() == 14));
    d.w.run(0.5);
    d.w.shot("many-files");
    assert_eq!(d.w.at("Send"), send);
    assert!(d.w.sees("file number 13.bin"), "the last one is in view");
    // the text can still be written
    d.w.write("All of them.");
    d.w.run(0.3);
    assert!(d.w.sees("All of them."), "{:?}", d.w.texts());
    d.w.tap("Send");
    d.gone();
    let names: Vec<String> = d.sent()[0].attachments.iter().map(|a| a.filename.clone()).collect();
    assert_eq!(names, (0..14).map(|k| format!("file number {k}.bin")).collect::<Vec<_>>());
}

/// "Talk" with Ron and "Other" with Noa.
fn two_talks(s: &mut State) {
    s.mail_from("Ron <ron@x.com>", "Talk", "How are you?", None, &["INBOX"], 30);
    s.mail_from("Noa <noa@x.com>", "Other", "Something else", None, &["INBOX"], 20);
}

/// A reply that's left in the middle: it's a draft, and it's there again.
#[test]
fn a_reply_left_alone() {
    let mut d = desk("left", two_talks, |s| s.undo_send = 0);
    d.open("Talk");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Half a rep");
    // back to the list, by mouse
    d.w.click(pos2(284.0, 90.0));
    d.w.run(0.5);
    d.calm();
    assert!(d.app().open.is_none());
    assert_eq!(d.drafts().iter().map(|x| x.1.trim_end().lines().next().unwrap_or("").to_string()).collect::<Vec<_>>(), ["Half a rep"]);
    assert!(d.w.texts().iter().any(|t| t.contains("Draft") && !t.contains("Drafts")), "the row says so: {:?}", d.w.texts());
    d.w.shot("left-reply");
    // (the list has its last word)
    d.w.run(8.0);
    d.calm();
    // another conversation, and a reply there
    d.w.tap("Other");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.w.run(0.5);
    d.w.shot("left-other");
    assert!(!d.w.sees("Half a rep"));
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Another");
    d.w.click(pos2(284.0, 90.0));
    d.w.run(8.0);
    d.calm();
    assert_eq!(d.drafts().len(), 2);
    // the first one again: as it was left, and it can go on
    d.w.tap("Talk");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.w.run(0.8);
    d.w.shot("left-reply-again");
    let p = d.w.at("Half a rep");
    d.w.click(p);
    d.w.key("End");
    d.w.write("ly.");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);
    let text = d.sent()[0].text.clone().unwrap();
    assert!(text.starts_with("Half a reply.") && text.contains("> How are you?"), "{text}");
    assert_eq!(d.drafts().len(), 1, "the other one is still there");
    // Esc in a reply only takes the cursor out of it
    d.w.click(pos2(284.0, 90.0));
    d.w.run(8.0);
    d.calm();
    d.w.tap("Other");
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.w.run(0.8);
    let p = d.w.at("Another");
    d.w.click(p);
    d.w.key("Escape");
    d.w.run(0.3);
    assert!(d.app().open.is_some() && d.focused().is_none() && d.w.sees("Another"));
}

/// "Send & archive", and taking that back.
#[test]
fn send_and_archive() {
    let mut d = desk("sendarchive", two_talks, |s| (s.undo_send, s.send_archive) = (5, true));
    d.go(Folder::Inbox);
    d.open("Talk");
    d.w.press('r');
    d.w.run(0.6);
    d.w.write("Done.");
    d.w.shot("send-archive");
    d.w.tap("Send & archive");
    d.w.run(1.0);
    assert!(d.app().open.is_none(), "back in the list");
    assert_eq!(d.rows(), ["Other"]);
    // Undo: it's all back
    d.w.tap("Undo");
    d.w.run(1.0);
    d.calm();
    // (the draft may be saved in it already: that's another message with labels of its own)
    assert_eq!(d.labels("Talk").split('|').next(), Some("INBOX"), "{}", d.labels("Talk"));
    assert_eq!(d.compose().body.lines().next(), Some("Done."));
    assert!(d.sent().is_empty());
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);
    assert!(d.labels("Talk").contains("INBOX"), "sent the usual way it stays");
}

/// Text, addresses and pictures from the clipboard.
#[test]
fn pasted() {
    let mut d = desk("pasted", |s| mails(s, 3), |s| s.undo_send = 0);
    d.w.press('c');
    d.w.run(0.6);
    d.w.paste("Ron Levi <ron@x.com>; \"Cohen, Noa\" <noa@x.com>\nlior@x.com");
    assert_eq!(who(&d.compose().to), ["Ron Levi <ron@x.com>", "Cohen, Noa <noa@x.com>", "lior@x.com"]);
    d.w.key("Tab");
    // (one line stays one line)
    d.w.paste("A subject\nin two lines");
    assert_eq!(d.compose().subject, "A subject in two lines");
    d.w.key("Tab");
    d.w.write("Before ");
    d.w.paste("line 1\r\nline 2");
    d.w.write(" after");
    assert_eq!(d.compose().body, "Before line 1\nline 2 after");
    // a picture (a screenshot) goes into the text
    let p = egui::ColorImage::filled([300, 200], egui::Color32::from_rgb(200, 60, 30));
    d.w.frame(vec![Event::PasteImage(std::sync::Arc::new(p))]);
    d.w.run(0.5);
    d.w.shot("pasted-picture");
    d.w.key("ctrl+Enter");
    d.gone();
    let m = &d.sent()[0];
    let html = m.html.as_deref().unwrap();
    assert_eq!(m.attachments.len(), 1);
    let cid = m.attachments[0].content_id.clone().expect("a name in the text");
    assert!(m.attachments[0].inline && html.contains(&format!("cid:{cid}")), "{html}");
    assert!(html.contains("Before line 1") && html.contains("line 2 after"), "{html}");
}

/// Files without a message: a new one, or the one that's open.
#[test]
fn files_dropped_on_the_window() {
    let mut d = desk("dropped", |s| mails(s, 3), |_| {});
    let f = d.file("dropped.txt", b"hello");
    let id = d.compose_with(f);
    assert_eq!(d.app().composes.len(), 1);
    assert_eq!(d.compose().id, id);
    d.w.app.acts.push(Act::ComposeNew);
    d.w.run(0.6);
    assert_eq!(d.app().composes.len(), 2);
}

/// Wherever one clicks in a message, typing goes on in it: the next letter isn't a shortcut that
/// archives the mail behind it. A click elsewhere is what gets one out.
#[test]
fn the_keyboard_stays_in_the_message() {
    let mut d = desk("stays", |s| two_talks(s), |s| s.undo_send = 0);
    d.write_to("ron@x.com", "Trip");
    d.w.write("a");
    let bar = |d: &Desk| d.app().composes.last().unwrap().ui.tools.unwrap();
    // on nothing: beside the text, between the buttons, at the edge
    let r = bar(&d);
    for (k, at) in [egui::pos2(r.left() - 8.0, r.top() - 60.0), egui::pos2(r.right() - 90.0, r.bottom() - 26.0), egui::pos2(r.left() - 10.0, r.bottom() - 4.0)].into_iter().enumerate() {
        d.w.click(at);
        d.w.run(0.2);
        d.w.write("e");
        assert_eq!(d.compose().body, "a".to_string() + &"e".repeat(k + 1), "a click at {at:?}");
    }
    // in the subject it goes on there
    d.w.tap("Trip");
    d.w.key("End");
    d.w.click(egui::pos2(r.right() - 90.0, r.bottom() - 26.0));
    d.w.run(0.2);
    d.w.write("s");
    assert_eq!(d.compose().subject, "Trips");
    // a menu that's closed again
    d.w.key("Tab");
    let more = d.w.at(crate::theme::icon::MORE_V);
    d.w.click(more);
    d.w.run(0.4);
    assert!(d.w.sees("Print"));
    d.w.key("Escape");
    d.w.run(1.2);
    d.w.write("e");
    assert_eq!((d.compose().body.as_str(), d.app().composes.len()), ("aeeee", 1));
    // elsewhere: the letters are shortcuts again
    let (k, row) = d.rows().into_iter().enumerate().find(|r| r.1 == "Talk" || r.1 == "Other").unwrap();
    d.w.click(egui::pos2(500.0, 700.0));
    d.w.run(0.2);
    d.w.app.cursor = Some(k);
    d.w.press('e');
    d.w.run(0.3);
    d.calm();
    assert_eq!((d.labels(&row).as_str(), d.compose().body.as_str()), ("", "aeeee"), "{:?} {:?}", d.app().writing(), d.w.said());
    // and a reply in its conversation
    let row = ["Talk", "Other"].into_iter().find(|r| d.labels(r).contains("INBOX")).unwrap();
    d.w.tap(row);
    assert!(d.w.until(10.0, |a| a.shown_now().is_some()));
    d.w.run(0.5);
    d.w.press('r');
    d.w.run(0.8);
    d.w.write("b");
    let r = bar(&d);
    // (left of the other message's window)
    d.w.click(egui::pos2(800.0, r.bottom() - 26.0));
    d.w.run(0.2);
    d.w.write("e");
    assert_eq!(d.app().composes.last().unwrap().body, "be");
    // Esc leaves it (as in Gmail)
    d.w.key("Escape");
    d.w.run(0.3);
    assert_eq!(d.app().writing(), None);
    d.w.run(0.5);
    assert_eq!(d.app().writing(), None);
}

impl Desk {
    /// Drops a file on the window and waits until it's attached.
    fn compose_with(&mut self, f: std::path::PathBuf) -> u64 {
        self.w.drop_files(vec![f]);
        assert!(self.w.until(10.0, |a| a.composes.last().is_some_and(|c| c.files.len() == 1)), "{:?}", self.w.texts());
        self.compose().id
    }
}
