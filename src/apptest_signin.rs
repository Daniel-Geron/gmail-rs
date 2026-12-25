//! Signing in (see apptest.rs): the first account, another one, those whose sign-in has ended, and
//! what can go wrong on the way. The stand-in is Google's sign-in, too.

use crate::apptest::{Desk, SPEED, mails, two_accounts};
use crate::auth;
use crate::config::{ClientCreds, Settings};
use crate::drive::Win;
use crate::fake::{Fake, Trouble};
use crate::keep::tests::scratch;
use crate::theme::icon;
use egui::pos2;

/// The app as Google knows it, at this stand-in.
fn client(g: &Fake) -> Option<ClientCreds> {
    Some(ClientCreds { id: "1-app.apps.googleusercontent.com".into(), secret: "not a secret".into(), host: Some(g.url.clone()) })
}

/// The window before anybody has signed in.
fn nobody(name: &str) -> Desk {
    let g = Fake::start();
    let me = format!("dana.{name}@gmail.com");
    {
        let mut s = g.now();
        s.me = me.clone();
        mails(&mut s, 4);
    }
    let s = Settings { notifications: false, images: false, ..Default::default() };
    let (c, store) = (client(&g), scratch(name));
    let w = Win::new(SPEED, |ctx| crate::app::App::with(ctx, s, c, vec![], store));
    let mut d = Desk { w, g, me };
    d.w.run(0.3);
    d
}

impl Desk {
    /// The sign-in page the browser was sent to last.
    fn page(&mut self, g: Option<&Fake>) -> String {
        let url = g.unwrap_or(&self.g).url.clone();
        let host = format!("{url}/accounts.google.com");
        for _ in 0..500 {
            // (the app opens it on a thread of its own)
            let l = self.w.launched(&host);
            if !l.is_empty() && self.w.app.signing_in.is_some() {
                return l;
            }
            self.w.frame(vec![]);
        }
        panic!("no page was opened");
    }

    /// Until the sign-in is over, one way or the other.
    fn back_in_the_app(&mut self) {
        assert!(self.w.until(20.0, |a| a.signing_in.is_none()));
        self.w.run(0.3);
    }
}

fn param(url: &str, k: &str) -> String {
    let v = url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{k}=")));
    String::from_utf8(crate::mime::percent_decode(v.unwrap_or_else(|| panic!("no {k} in {url}")))).unwrap()
}

#[test]
fn the_first_account() {
    let mut d = nobody("first");
    d.w.shot("welcome");
    assert!(d.w.sees("Sign in with your Google account to read your mail here."), "{:?}", d.w.texts());
    d.w.tap("Sign in with Google");
    let url = d.page(None);
    // what Google is asked for
    assert_eq!((param(&url, "prompt"), param(&url, "access_type"), param(&url, "code_challenge_method"), param(&url, "client_id")), ("select_account consent".into(), "offline".into(), "S256".into(), "1-app.apps.googleusercontent.com".into()));
    assert!(param(&url, "redirect_uri").starts_with("http://127.0.0.1:"));
    for want in ["https://mail.google.com/", "gmail.settings.basic", "calendar.events", "openid", "email", "profile"] {
        assert!(param(&url, "scope").contains(want), "{want}: {url}");
    }
    assert!(!url.contains("login_hint"));
    d.w.run(0.3);
    d.w.shot("welcome-waiting");
    assert!(d.w.sees("Finish signing in with your browser…") && !d.w.sees("Sign in with Google"));
    // given up
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert!(d.w.sees("Sign in with Google") && d.app().sign_in_error.is_none(), "{:?}", d.w.texts());
    // refused on Google's page
    d.w.tap("Sign in with Google");
    let was = url;
    let mut url = d.page(None);
    while url == was {
        d.w.run(0.0);
        url = d.page(None);
    }
    assert!(d.g.browser(&url, "all").contains("Sign-in didn't complete"));
    d.back_in_the_app();
    assert!(d.w.sees("Access was denied on Google's page.") && d.w.sees("Sign in with Google"), "{:?}", d.w.texts());
    // without the tick for the mail
    let (g, w) = (&d.g, &mut d.w);
    let mut again = |but: &str| {
        let was = w.launched(&format!("{}/accounts.google.com", g.url));
        w.tap("Sign in with Google");
        let mut url = was.clone();
        while url == was {
            w.run(0.0);
            url = w.launched(&format!("{}/accounts.google.com", g.url));
        }
        let page = g.browser(&url, but);
        assert!(w.until(20.0, |a| a.signing_in.is_none()));
        w.run(0.3);
        page
    };
    again("mail.google.com");
    assert_eq!(d.app().sign_in_error.as_deref(), Some(auth::NO_MAIL));
    d.w.shot("welcome-no-mail");
    assert!(d.w.sees("tick the box for Gmail on Google's page."), "{:?}", d.w.texts());
    // the connection breaks when it's nearly done, twice
    let (g, w) = (&d.g, &mut d.w);
    g.trouble("googleapis.com/token", &[Trouble::Refuse, Trouble::Refuse]);
    g.trouble("googleapis.com/v1/userinfo", &[Trouble::NoAnswer]);
    let was = w.launched(&format!("{}/accounts.google.com", g.url));
    w.tap("Sign in with Google");
    let mut url = was.clone();
    while url == was {
        w.run(0.0);
        url = w.launched(&format!("{}/accounts.google.com", g.url));
    }
    // (a browser asks for the page's little picture, too: that isn't the answer)
    let stray = crate::auth::agent().get(format!("{}/favicon.ico", param(&url, "redirect_uri"))).call().unwrap();
    assert_eq!(stray.status().as_u16(), 404);
    assert!(g.browser(&url, "").contains("You're signed in"));
    d.back_in_the_app();
    d.calm();
    assert_eq!(d.w.said(), format!("Signed in as {}.", d.me));
    assert_eq!(d.rows(), ["Subject 0", "Subject 1", "Subject 2", "Subject 3"]);
    d.w.shot("welcome-done");
    let a = &d.app().accts[0];
    assert_eq!((a.info.email.as_str(), a.info.name.as_str(), a.error.as_deref()), (d.me.as_str(), "Dana Levi", None));
    assert_eq!((d.app().s.accounts.len(), d.app().s.active.as_str()), (1, d.me.as_str()));
    assert!(auth::stored_refresh_token(&d.me).is_some_and(|t| t.starts_with("refresh-t")));
    // and it's good for writing right away
    d.write_to("ron@x.com", "Hello from here");
    d.w.key("ctrl+Enter");
    d.gone();
    assert_eq!(d.sent().len(), 1);
}

/// "Send mail as": mail goes out under the name that's set in Gmail, not the account's own; and
/// it can be changed here.
#[test]
fn the_name_others_see() {
    let mut d = nobody("sender");
    d.g.now().sent_name = "Dana's Bakery".into();
    d.w.tap("Sign in with Google");
    let url = d.page(None);
    d.g.browser(&url, "");
    d.back_in_the_app();
    d.calm();
    let me = d.me.clone();
    let names = |d: &Desk| {
        let i = &d.app().accts[0].info;
        assert_eq!(d.app().s.accounts[0], *i, "kept for the next start");
        (i.name.clone(), i.sent_name.clone())
    };
    assert_eq!(names(&d), ("Dana Levi".to_string(), "Dana's Bakery".to_string()));
    d.write_to("ron@x.com", "Bread");
    d.w.key("ctrl+Enter");
    d.gone();
    let from = |d: &Desk| d.sent().pop().map(|m| (m.from.name, m.from.email)).unwrap();
    assert_eq!(from(&d), ("Dana's Bakery".to_string(), me.clone()));

    // another one, while a message is being written
    d.write_to("ron@x.com", "Cake");
    let open = |d: &mut Desk| {
        d.w.app.acts.push(crate::app::Act::Settings);
        d.w.run(1.2);
        d.w.tap("Accounts");
        d.w.run(0.8);
        d.w.tap("Edit info");
        d.w.run(0.6);
    };
    open(&mut d);
    d.w.shot("sent-name");
    let ask = format!("The name others see on mail you send from {me}");
    assert!(d.w.sees("Send mail as: Dana's Bakery") && d.w.sees(&ask) && d.w.sees("Dana's Bakery"), "{:?}", d.w.texts());
    // (nothing changed yet: it's the one that was set)
    assert!(matches!(&d.app().popup, Some(crate::app::Popup::SentName { own: false, name, .. }) if name == "Dana's Bakery"));
    // the account's own
    let own = |d: &mut Desk| {
        let r = d.w.seen().into_iter().find(|t| t.0 == "Dana Levi" && t.1.top() > 400.0).unwrap().1.center();
        d.w.click(r);
    };
    own(&mut d);
    d.w.run(0.1);
    d.w.tap("Save changes");
    d.w.run(0.3);
    d.calm();
    assert_eq!((names(&d).1.as_str(), d.g.now().sent_name.as_str()), ("", ""));
    assert_eq!(d.w.said(), format!("Mail you send from {me} says \"Dana Levi\" now."));
    assert!(d.w.sees("Send mail as: Dana Levi"));
    // typed: that's the one then, and Enter saves it
    d.w.tap("Edit info");
    d.w.run(0.6);
    assert!(matches!(&d.app().popup, Some(crate::app::Popup::SentName { own: true, .. })));
    d.w.tap("Another name");
    d.w.paste("דנה לוי");
    assert!(matches!(&d.app().popup, Some(crate::app::Popup::SentName { own: false, .. })));
    d.w.shot("sent-name-typed");
    d.w.key("Enter");
    d.w.run(0.3);
    d.calm();
    assert!(d.app().popup.is_none());
    assert_eq!((names(&d).1.as_str(), d.g.now().sent_name.as_str()), ("דנה לוי", "דנה לוי"));
    // the message that was open the whole time has it, too
    let c = d.app().composes.last().unwrap();
    assert_eq!((c.subject.as_str(), c.from.name.as_str()), ("Cake", "דנה לוי"));
    d.w.tap("Send");
    d.gone();
    assert_eq!(from(&d), ("דנה לוי".to_string(), me.clone()));

    // without the permission Google asks for: it stays as it was, and says what to do
    d.g.trouble("PATCH /gmail/v1/users/me/settings/sendAs", &[Trouble::Status(403, "Request had insufficient authentication scopes.")]);
    d.w.tap("Edit info");
    d.w.run(0.6);
    own(&mut d);
    d.w.run(0.1);
    d.w.tap("Save changes");
    d.w.run(0.3);
    d.calm();
    d.w.run(0.6);
    assert!(d.w.sees("Sign in again") && d.w.texts().iter().any(|t| t.contains("one more permission")), "{:?}", d.w.texts());
    assert_eq!(names(&d).1, "דנה לוי");
}

/// A second account, from the menu at the top right; and gone again.
#[test]
fn another_account() {
    let mut d = nobody("second");
    let other = Fake::start();
    {
        let mut s = other.now();
        s.me = "work.second@gmail.com".into();
        s.next = 7000;
        s.mail_from("Boss <boss@work.com>", "Numbers", "By Monday.", None, &["INBOX", "UNREAD"], 3);
    }
    d.w.tap("Sign in with Google");
    let url = d.page(None);
    d.g.browser(&url, "");
    d.back_in_the_app();
    d.calm();
    d.w.app.client = client(&other);
    // the menu with the accounts
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    d.w.shot("account-menu");
    assert!(d.w.sees("Signed in as") && d.w.sees("Hi, Dana!") && !d.w.sees("Your other accounts") && d.w.sees(&format!("Sign out of {}", d.me)), "{:?}", d.w.texts());
    d.w.tap("Add another account");
    let url = d.page(Some(&other));
    d.w.run(0.2);
    assert!(!d.app().account_menu);
    other.browser(&url, "");
    d.back_in_the_app();
    d.calm();
    // it's the one on screen
    assert_eq!((d.app().accts.len(), d.app().cur, d.rows()), (2, 1, vec!["Numbers".to_string()]));
    assert_eq!(d.w.said(), "Signed in as work.second@gmail.com.");
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    d.w.shot("account-menu-two");
    assert!(d.w.sees("Your other accounts (1)") && d.w.sees("Ctrl+1"), "{:?}", d.w.texts());
    // a click beside it closes it
    d.w.click(pos2(600.0, 700.0));
    d.w.run(0.6);
    assert!(!d.app().account_menu && d.app().open.is_none());
    // ... a click on its button, too
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    assert!(d.app().account_menu);
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    assert!(!d.app().account_menu);
    // to the first one, from there
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    let me = d.me.clone();
    let row = d.w.seen().into_iter().filter(|t| t.0 == me && t.1.top() > 200.0).map(|t| t.1.center()).next().expect("the first account");
    d.w.click(row);
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().cur, d.app().account_menu, d.rows().len()), (0, false, 4));
    // back by its picture, and out of it for good
    d.w.click(pos2(1127.0, 32.0));
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.app().cur, 1);
    let token = auth::stored_refresh_token("work.second@gmail.com").unwrap();
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    d.w.tap("Sign out of work.second@gmail.com");
    d.w.run(0.4);
    d.w.shot("sign-out");
    assert!(d.w.sees("Sign out of work.second@gmail.com? Its notifications stop too."), "{:?}", d.w.texts());
    d.w.tap("Cancel");
    d.w.run(1.2);
    assert_eq!(d.app().accts.len(), 2);
    d.w.click(pos2(1270.0, 32.0));
    d.w.run(0.4);
    d.w.tap("Sign out of work.second@gmail.com");
    d.w.run(0.4);
    d.w.key("Enter");
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().accts.len(), d.app().s.accounts.len(), d.rows().len()), (1, 1, 4));
    assert_eq!(d.w.said(), "Signed out of work.second@gmail.com.");
    for _ in 0..200 {
        if !other.now().revoked.is_empty() {
            break;
        }
        d.w.run(0.0);
    }
    assert_eq!((other.now().revoked.clone(), auth::stored_refresh_token("work.second@gmail.com")), (vec![token], None));
}

/// Both sign-ins have ended: one after the other, starting at the line at the top.
#[test]
fn signed_in_again() {
    let (mut d, g2) = two_accounts("again", |s| mails(s, 3), |s| drop(s.mail_from("Boss <boss@work.com>", "Numbers", "By Monday.", None, &["INBOX"], 3)), |_| {});
    d.g.now().signed_out = true;
    g2.now().signed_out = true;
    d.w.app.client = client(&d.g);
    d.w.key("F5");
    assert!(d.w.until(20.0, |a| a.accts[0].signed_out()));
    d.w.app.poll(1);
    assert!(d.w.until(20.0, |a| a.accts[1].signed_out()));
    d.w.run(0.4);
    d.w.shot("ended");
    assert!(d.w.sees(&format!("{}: please sign in again.", d.me)), "{:?}", d.w.texts());
    // something written meanwhile waits
    d.write_to("ron@x.com", "Patient");
    d.w.key("ctrl+Enter");
    d.w.run(8.0);
    assert_eq!(d.sent().len(), 0);
    let at_the_top = |d: &Desk, what: &str| d.w.seen().into_iter().find(|t| t.0 == what && t.1.top() < 130.0).unwrap_or_else(|| panic!("no {what}: {:?}", d.w.texts())).1.center();
    let p = at_the_top(&d, "Sign in");
    d.w.click(p);
    let url = d.page(None);
    d.w.run(0.3);
    // Google is told whose it is to be
    assert_eq!((param(&url, "login_hint"), param(&url, "prompt")), (d.me.clone(), "consent".into()));
    d.w.shot("ended-waiting");
    assert!(d.w.sees("Finish signing in with your browser…"));
    let p = at_the_top(&d, "Cancel");
    d.w.click(p);
    d.w.run(0.6);
    assert!(d.app().signing_in.is_none() && d.w.sees(&format!("{}: please sign in again.", d.me)));
    let was = url;
    let p = at_the_top(&d, "Sign in");
    d.w.click(p);
    let mut url = was.clone();
    while url == was {
        d.w.run(0.0);
        url = d.page(None);
    }
    d.g.browser(&url, "");
    d.back_in_the_app();
    d.w.shot("ended-one");
    assert_eq!(d.w.toast(), format!("Signed in as {}. work.again@gmail.com is signed out, too.", d.me));
    // (what waited goes out)
    d.gone();
    assert_eq!(d.sent().len(), 1);
    // the next one, right from there
    d.w.app.client = client(&g2);
    let p = d.w.seen().into_iter().filter(|t| t.0 == "Sign in" && t.1.top() > 700.0).map(|t| t.1.center()).next().expect("on to the next");
    d.w.click(p);
    let url = d.page(Some(&g2));
    assert_eq!(param(&url, "login_hint"), "work.again@gmail.com");
    g2.browser(&url, "");
    d.back_in_the_app();
    d.calm();
    assert_eq!(d.w.said(), "Signed in as work.again@gmail.com.");
    // (one goes on where one was)
    assert_eq!((d.app().cur, d.app().accts.iter().all(|a| !a.signed_out())), (0, true));
    d.w.click(pos2(1127.0, 32.0));
    d.w.run(0.3);
    d.calm();
    assert_eq!(d.rows(), ["Numbers"]);
}

/// On Google's page another account is chosen than the one it was for.
#[test]
fn the_other_one_is_chosen() {
    let (mut d, g2) = two_accounts("mixup", |s| mails(s, 3), |s| drop(s.mail_from("Boss <boss@work.com>", "Numbers", "By Monday.", None, &["INBOX"], 3)), |_| {});
    d.g.now().signed_out = true;
    d.w.app.client = client(&g2);
    d.w.key("F5");
    assert!(d.w.until(20.0, |a| a.accts[0].signed_out()));
    d.w.run(0.4);
    let p = d.w.seen().into_iter().find(|t| t.0 == "Sign in" && t.1.top() < 130.0).expect("the line at the top").1.center();
    d.w.click(p);
    let url = d.page(Some(&g2));
    assert_eq!(param(&url, "login_hint"), d.me);
    g2.browser(&url, "");
    d.back_in_the_app();
    // it's said that the first one still is where it was
    assert_eq!(d.w.toast(), format!("Signed in as work.mixup@gmail.com. {} is signed out, too.", d.me));
    assert_eq!((d.app().accts.len(), d.app().cur, d.app().accts[0].signed_out()), (2, 0, true));
}

/// The settings' own way to do it, and what it says when it doesn't work.
#[test]
fn from_the_settings() {
    let (mut d, g2) = two_accounts("inset", |s| mails(s, 3), |_| {}, |_| {});
    d.w.app.acts.push(crate::app::Act::Settings);
    d.w.run(0.4);
    d.w.tap("Accounts");
    d.w.run(0.4);
    d.w.shot("settings-accounts");
    assert_eq!(d.w.texts().iter().filter(|t| *t == "Sign in again").count(), 2);
    // without a Google client there's no way to sign in
    d.w.tap("Add another account");
    d.w.run(0.4);
    assert!(d.w.toast().starts_with("Couldn't sign in. No Google OAuth client found."), "{:?}", d.w.toast());
    d.w.app.client = client(&g2);
    d.w.tap("Add another account");
    let url = d.page(Some(&g2));
    d.w.run(0.3);
    assert!(d.w.sees("Finish signing in with your browser…") && !d.w.sees("Add another account"));
    let old = d.w.launched(&format!("{}/accounts.google.com", g2.url));
    d.w.tap("Cancel");
    d.w.run(0.4);
    // the page is still open in the browser: its answer comes to nothing
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(auth::agent().get(param(&old, "redirect_uri")).call().is_err());
    d.w.tap("Add another account");
    let mut next = url.clone();
    while next == url {
        d.w.run(0.0);
        next = d.page(Some(&g2));
    }
    g2.browser(&next, "all");
    d.back_in_the_app();
    d.w.shot("settings-accounts-denied");
    assert_eq!(d.w.toast(), "Couldn't sign in. Access was denied on Google's page.");
    assert!(d.w.texts().iter().any(|t| t == "Access was denied on Google's page."), "{:?}", d.w.texts());
    // the other account, from here
    d.w.tap("Switch");
    d.w.run(0.4);
    d.calm();
    assert_eq!((d.app().cur, d.app().page == crate::app::Page::Mail), (1, true));
    let gear = d.w.at(icon::SETTINGS);
    d.w.click(gear);
    d.w.run(0.4);
    assert!(d.app().page == crate::app::Page::Settings);
    d.w.click(gear);
    d.w.run(0.4);
    assert!(d.app().page == crate::app::Page::Mail);
}
