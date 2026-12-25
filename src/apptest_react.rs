//! More of the whole app against the stand-in (see apptest.rs): reactions with an emoji.

use crate::apptest::{Desk, desk, mails};
use crate::fake::{State, Trouble};
use crate::theme::icon;
use egui::Pos2;

/// Somebody's reaction to the message with this id, the way Gmail sends one.
pub(crate) fn reaction(s: &mut State, from: &str, to: &str, thread: &str, emoji: &str) {
    let (n, date) = (s.next, s.clock());
    let part = |mime: &str, text: &str| format!("--b\r\nContent-Type: {mime}; charset=utf-8\r\n\r\n{text}\r\n");
    let parts = part("text/plain", emoji) + &part("text/vnd.google.email-reaction+json", &format!("{{\"version\":1,\"emoji\":\"{emoji}\"}}")) + &part("text/html", &format!("<p>{emoji}</p>"));
    s.put(&format!("From: {from}\r\nTo: x@x.com\r\nSubject: Re: Plan\r\nIn-Reply-To: {to}\r\nMessage-ID: <r{n}@x.com>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n{parts}--b--"), Some(thread), &["INBOX", "UNREAD"], date);
}

fn plan(s: &mut State) {
    s.mail_from("Ron Cohen <ron@x.com>", "Plan", "Shall we go on Friday?", None, &["INBOX"], 30);
}

impl Desk {
    /// The smileys on screen: the message's own and the one next to "Forward", from the top.
    fn smileys(&self) -> Vec<Pos2> {
        let mut v: Vec<Pos2> = self.w.seen().into_iter().filter(|t| t.0 == icon::SMILE).map(|t| t.1.center()).collect();
        v.sort_by(|a, b| a.y.total_cmp(&b.y));
        v
    }

    /// An emoji in the open picker: the `n`th of those that look like this.
    fn emoji(&mut self, e: &str, n: usize) {
        let all: Vec<_> = self.w.seen().into_iter().filter(|t| t.0 == e && t.1.height() > 20.0).collect();
        self.w.click(all.get(n).unwrap_or_else(|| panic!("no {e}: {:?}", self.w.texts())).1.center());
        self.w.run(0.3);
    }
}

#[test]
fn reacting() {
    let mut d = desk("reacting", |s| {
        mails(s, 3);
        plan(s);
    }, |s| s.undo_send = 5);
    d.open("Plan");
    assert_eq!(d.smileys().len(), 2);
    // under the message, by a click
    let p = d.smileys()[1];
    d.w.click(p);
    d.w.run(0.6);
    d.w.shot("react-picker");
    assert!(d.w.sees("Frequently used") && d.w.sees("Smileys & emotion"));
    d.emoji("👍", 0);
    assert!(d.w.sees("👍  1"), "it's there at once: {:?}", d.w.texts());
    assert!(!d.w.sees("Frequently used"));
    d.w.until_seen(20.0, "Reaction sent");
    d.w.shot("reacted");
    assert!(d.sent().is_empty(), "it can be taken back for 5 seconds");
    d.gone();
    {
        let g = d.g.now();
        let first = g.mail.iter().find(|m| m.read().subject == "Plan").unwrap().read();
        let sent = g.sent()[0].read();
        assert_eq!((sent.reaction.as_deref(), sent.in_reply_to.as_str(), sent.thread_id.as_str(), sent.to[0].email.as_str()), (Some("👍"), first.message_id.as_str(), first.thread_id.as_str(), "ron@x.com"));
        // (other mail apps show it as a mail)
        assert!(sent.text.as_deref().unwrap_or("").contains("👍") && sent.html.as_deref().unwrap_or("").contains("👍"));
    }
    d.w.run(8.0);
    d.calm();
    // (it's a chip, not a message of its own)
    assert_eq!((d.app().shown_messages().len(), d.w.sees("👍  1"), d.drafts().len()), (1, true, 0));
    // one's own is there already: a click on it does nothing
    d.w.tap("👍  1");
    d.w.run(1.0);
    assert_eq!(d.app().sends.iter().filter(|s| !matches!(s.at, crate::sending::State::Sent(..))).count(), 0);
}

/// Other people's: a click on theirs adds mine.
#[test]
fn what_others_reacted() {
    let mut d = desk("others", |s| {
        plan(s);
        let m = s.mail[0].clone();
        let to = m.read().message_id;
        reaction(s, "Ron Cohen <ron@x.com>", &to, &m.thread, "❤\u{FE0F}");
        // (some apps leave the sign out)
        reaction(s, "Noa <noa@x.com>", &to, &m.thread, "❤");
        reaction(s, "Noa <noa@x.com>", &to, &m.thread, "🎉");
    }, |s| s.undo_send = 0);
    d.open("Plan");
    assert!(d.w.sees("❤  2") && d.w.sees("🎉  1"), "{:?}", d.w.texts());
    assert_eq!(d.app().shown_messages().len(), 1);
    let p = d.w.at("❤  2");
    d.w.hover(p);
    d.w.run(0.8);
    assert!(d.w.sees("Ron Cohen, Noa"), "{:?}", d.w.texts());
    d.w.shot("reactions-others");
    d.w.click(p);
    d.w.run(0.5);
    assert!(d.w.sees("❤  3"));
    d.gone();
    assert_eq!(d.sent()[0].reaction.as_deref(), Some("❤\u{FE0F}"), "in color for everybody");
    // one more comes while the mail is open
    {
        let mut g = d.g.now();
        let m = g.mail[0].clone();
        let to = m.read().message_id;
        reaction(&mut g, "Lea <lea@x.com>", &to, &m.thread, "🎉");
    }
    assert!(d.w.until(20.0, |a| a.shown_now().is_some_and(|t| t.messages.len() == 6)));
    d.w.run(0.5);
    assert!(d.w.sees("🎉  2") && d.w.sees("❤  3"), "{:?}", d.w.texts());
    // the button at the end of the chips
    let y = d.w.at("🎉  2").y;
    let p = d.smileys().into_iter().find(|p| (p.y - y).abs() < 6.0).expect("a button next to the chips");
    d.w.click(p);
    d.w.run(0.5);
    d.w.write("fire");
    d.w.run(0.3);
    d.w.shot("react-search");
    assert!(!d.w.sees("Frequently used"));
    d.w.key("Enter");
    d.w.run(0.5);
    assert!(d.w.sees("🔥  1"), "{:?}", d.w.texts());
    d.gone();
    assert_eq!(d.sent().len(), 2);
}

/// From the ⋮ menu, taken back, refused, and what's used comes first the next time.
#[test]
fn a_reaction_taken_back() {
    let mut d = desk("unreact", |s| plan(s), |s| s.undo_send = 5);
    d.open("Plan");
    d.message_menu("Shall we go on Friday?", "Add reaction");
    d.w.run(0.8);
    d.w.shot("react-from-menu");
    assert!(d.w.sees("Frequently used") && !d.w.sees("Show original"), "{:?}", d.w.texts());
    // (the search has the keyboard)
    d.w.write("fox");
    d.w.key("Enter");
    d.w.run(1.5);
    assert!(d.w.sees("🦊  1"), "{:?}", d.w.texts());
    d.w.tap("Undo");
    d.w.run(0.5);
    assert_eq!((d.w.toast().as_str(), d.w.sees("🦊  1")), ("Reaction removed.", false));
    d.w.run(8.0);
    d.calm();
    assert_eq!((d.sent().len(), d.drafts().len(), d.app().store.keys().len()), (0, 0, 0));
    // next time it's the first one
    let p = d.smileys()[0];
    d.w.click(p);
    d.w.run(0.5);
    assert_eq!(&d.app().emoji_often[..2], ["🦊", "👍"]);
    // Esc closes only this
    d.w.key("Escape");
    d.w.run(1.2);
    assert!(!d.w.sees("Frequently used") && d.app().shown_now().is_some());

    // Gmail says no
    d.g.trouble("drafts/send", &[Trouble::Status(400, "Reactions aren't allowed here")]);
    let p = d.smileys()[1];
    d.w.click(p);
    d.w.run(0.5);
    d.emoji("👍", 0);
    assert!(d.w.until(20.0, |a| a.sends.is_empty()));
    d.w.run(0.5);
    assert!(d.w.toast().starts_with("Your reaction wasn't sent."), "{:?}", d.w.toast());
    d.w.shot("react-refused");
    assert_eq!((d.w.sees("👍  1"), d.app().composes.len(), d.app().popup.is_none()), (false, 0, true));
    d.calm();
    assert_eq!((d.sent().len(), d.drafts().len(), d.app().store.keys().len()), (0, 0, 0));

    // offline: it waits like any message
    d.g.now().offline = true;
    let p = d.smileys()[1];
    d.w.click(p);
    d.w.run(0.5);
    d.emoji("👍", 0);
    assert!(d.w.until(30.0, |a| a.sends.iter().any(|s| s.waits())));
    d.w.run(0.3);
    assert_eq!(d.w.toast(), "You're offline. The reaction is sent when there's a connection again.");
    d.g.now().offline = false;
    assert!(d.w.until(60.0, |a| a.sends.iter().all(|s| !s.waits())));
    d.gone();
    assert_eq!(d.sent()[0].reaction.as_deref(), Some("👍"));
}

/// Where Gmail doesn't offer it.
#[test]
fn no_reactions_here() {
    let mut d = desk("noreact", |s| {
        let me = s.me.clone();
        let date = s.clock();
        let many: String = (0..21).map(|k| format!(", p{k}@x.com")).collect();
        for (k, (subject, to, more)) in [
            ("A list", me.clone(), "List-Unsubscribe: <https://x.com/off>\r\n"),
            ("A crowd", format!("{me}{many}"), ""),
            ("Blind copy", "boss@x.com".to_string(), ""),
            ("Answers elsewhere", me.clone(), "Reply-To: office@x.com\r\n"),
            ("Same answers", me.clone(), "Reply-To: Ron <RON@x.com>\r\n"),
        ].into_iter().enumerate() {
            s.put(&format!("From: Ron <ron@x.com>\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <n{k}@x.com>\r\n{more}Content-Type: text/plain; charset=utf-8\r\n\r\nText."), None, &["INBOX"], date - k as i64 * 60_000);
        }
    }, |_| {});
    for (subject, offered) in [("A list", false), ("A crowd", false), ("Blind copy", false), ("Answers elsewhere", false), ("Same answers", true)] {
        d.open(subject);
        assert_eq!(!d.smileys().is_empty(), offered, "{subject}");
        d.w.press('u');
        d.w.run(0.4);
        d.calm();
    }
}
