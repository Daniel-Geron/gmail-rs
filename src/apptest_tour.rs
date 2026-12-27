//! A walk through everything that can be opened, by mouse, in several sizes and colors: nothing may
//! clash, be missing or stay open, and there's a picture of each thing to look at.

use crate::app::{Act, App, Popup};
use crate::config::{Settings, ThemePref};
use crate::drive::Win;
use crate::mail::{Account, Folder};
use crate::model::*;
use crate::theme::icon;
use egui::{Pos2, pos2, vec2};

struct Tour {
    w: Win,
    name: &'static str,
    n: usize,
    size: (f32, f32),
    /// what wasn't as it should be
    wrong: Vec<String>,
}

impl Drop for Tour {
    fn drop(&mut self) {
        self.w.app.store.delete();
    }
}

impl Tour {
    /// The demo's mail: there's something of everything in it.
    fn new(name: &'static str, size: (f32, f32), set: impl FnOnce(&mut Settings)) -> Tour {
        let mut s = Settings { demo: true, accounts: crate::demo::accounts(), ..Default::default() };
        s.active = s.accounts[0].email.clone();
        set(&mut s);
        let account = |(i, info): (usize, &crate::config::AccountInfo)| {
            let mut a = Account { info: info.clone(), labels: crate::demo::labels(i), ..Default::default() };
            a.unread = a.label_unread(INBOX);
            a
        };
        let accts = s.accounts.iter().enumerate().map(account).collect();
        let mut w = Win::new(4.0, |ctx| App::with(ctx, s, None, accts, crate::keep::tests::scratch(&format!("tour-{name}"))));
        w.resize(size.0, size.1);
        w.run(1.5);
        Tour { w, name, n: 0, size, wrong: vec![] }
    }

    fn shot(&mut self, what: &str) {
        self.w.shot(&format!("tour-{}-{:02}-{what}", self.name, self.n));
        self.n += 1;
    }

    /// Something opens with this; it says `text`, and Esc closes it again.
    fn opens(&mut self, what: &str, text: &str, open: impl FnOnce(&mut Win)) {
        open(&mut self.w);
        self.w.run(0.8);
        self.shot(what);
        if !self.w.sees(text) {
            self.wrong.push(format!("{what}: no {text:?}"));
        }
        self.fits(what);
        for _ in 0..3 {
            self.w.key("Escape");
            self.w.run(1.2);
            if self.w.app.popup.is_none() && !egui::Popup::is_any_open(&self.w.ctx) {
                break;
            }
        }
        if self.w.app.popup.is_some() || egui::Popup::is_any_open(&self.w.ctx) {
            self.wrong.push(format!("{what}: stays open"));
            self.w.app.popup = None;
        }
    }

    /// Menus and dialogs aren't cut off by the window's edges.
    fn fits(&mut self, what: &str) {
        let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(self.size.0, self.size.1)).expand(1.0);
        let layers = self.w.ctx.memory(|m| m.areas().visible_layer_ids());
        for l in layers.into_iter().filter(|l| l.order == egui::Order::Foreground) {
            if let Some(r) = self.w.ctx.memory(|m| m.area_rect(l.id)).filter(|r| !screen.contains_rect(*r)) {
                self.wrong.push(format!("{what}: cut off, at {r:?}"));
            }
        }
    }

    /// No text goes over the right edge of the page.
    fn inside(&mut self, what: &str) {
        let edge = self.size.0 - 14.0;
        for (text, r) in self.w.seen().into_iter().filter(|t| t.1.right() > edge && t.1.top() > 64.0) {
            self.wrong.push(format!("{what}: {text:?} goes to {}, the page to {edge}", r.right()));
        }
    }

    fn go(&mut self, f: Folder) {
        self.w.app.acts.push(Act::Go(f));
        self.w.run(1.2);
    }

    /// The last one of these icons further down than that.
    fn below(&self, icon: &str, y: f32) -> Pos2 {
        self.w.seen().into_iter().filter(|t| t.0 == icon && t.1.top() > y).map(|t| t.1.center()).last().unwrap_or_else(|| panic!("no {icon:?} under {y}"))
    }

    /// ... and the first one.
    fn first(&self, icon: &str) -> Pos2 {
        self.w.seen().into_iter().find(|t| t.0 == icon).map(|t| t.1.center()).unwrap_or_else(|| panic!("no {icon:?}"))
    }
}

fn tour(name: &'static str, size: (f32, f32), set: impl FnOnce(&mut Settings)) {
    let mut t = Tour::new(name, size, set);
    let wide = size.0 > 1000.0;
    t.shot("list");

    // -------------------------------------------------------------- the list
    let row = t.w.at("Quickship");
    t.w.hover(row + vec2(60.0, 0.0));
    t.w.run(0.5);
    t.shot("row-hovered");
    t.opens("row-menu", "Forward as attachment", |w| w.right_click(row + vec2(60.0, 0.0)));
    let tool = 90.0;
    let boxes = t.first(icon::BOX) + vec2(23.0, 0.0);
    t.opens("select-menu", "Unread", |w| w.click(boxes));
    let more = t.first(icon::MORE_V);
    t.opens("list-more", "Mark all as read", |w| w.click(more));
    // with something selected
    let tick = t.below(icon::BOX, tool + 10.0);
    let first = t.w.seen().into_iter().find(|x| x.0 == icon::BOX && x.1.top() > tool + 10.0).map(|x| x.1.center()).unwrap_or(tick);
    t.w.click(first);
    t.w.run(0.6);
    t.shot("selected");
    let more = t.first(icon::MORE_V);
    t.opens("selected-more", "Filter messages like this", |w| w.click(more));
    let p = t.first(icon::CLOCK);
    let snooze = t.w.seen().into_iter().filter(|x| x.0 == icon::CLOCK && x.1.top() < tool + 20.0).map(|x| x.1.center()).next().unwrap_or(p);
    t.opens("snooze", "Tomorrow", |w| w.click(snooze));
    let p = t.first(icon::MOVE);
    t.opens("move-to", "Create new", |w| w.click(p));
    let p = t.w.seen().into_iter().filter(|x| x.0 == icon::LABEL && x.1.top() < tool + 20.0 && x.1.top() > 60.0).map(|x| x.1.center()).next().expect("the label button");
    t.opens("label-as", "Create new", |w| w.click(p));
    t.w.click(first);
    t.w.run(0.4);

    // -------------------------------------------------------------- the left column
    if t.w.sees("Labels") {
        t.w.tap("More");
        t.w.run(1.0);
        t.shot("nav-more");
        if let Some(r) = t.w.seen().into_iter().find(|x| x.0 == "Family" && x.1.left() < 200.0).map(|x| x.1) {
            t.w.hover(r.center());
            t.w.run(0.4);
            let dots = t.w.seen().into_iter().filter(|x| x.0 == icon::MORE_V && x.1.left() < 256.0).map(|x| x.1.center()).next().expect("the label's menu");
            t.opens("label-menu", "Remove label", |w| w.click(dots));
        }
        if let Some(r) = t.w.find("Create new label") {
            t.opens("new-label", "Please enter a new label name:", |w| w.click(r.center()));
        }
        t.w.tap("Less");
        t.w.run(0.6);
    }

    // -------------------------------------------------------------- searching
    t.w.press('/');
    t.w.run(0.6);
    t.shot("search-empty");
    t.w.write("ma");
    t.w.run(0.6);
    t.shot("search-typed");
    t.w.key("Escape");
    t.w.key("Escape");
    t.w.run(0.6);
    let p = t.first(icon::TUNE);
    t.opens("search-options", "Includes the words", |w| w.click(p));
    t.w.press('/');
    t.w.key("ctrl+A");
    t.w.write("the\n");
    t.w.run(1.2);
    t.shot("search-results");
    t.inside("search-results");
    for (chip, says) in [("From", "Name or email"), ("Any time", "Older than a week"), ("To", "Name or email")] {
        if let Some(r) = t.w.find(chip) {
            t.opens(&format!("chip-{}", chip.to_lowercase().replace(' ', "-")), says, |w| w.click(r.center()));
        }
    }
    t.go(Folder::Search("nothinglikethis".into()));
    t.shot("search-nothing");
    t.inside("search-nothing");
    t.go(Folder::All);

    // -------------------------------------------------------------- the top right
    let p = pos2(size.0 - 40.0, 32.0);
    t.w.click(p);
    t.w.run(0.8);
    t.shot("accounts");
    if !t.w.sees("Add another account") {
        t.wrong.push("accounts: nothing to add one".into());
    }
    t.fits("accounts");
    t.w.click(pos2(210.0, 100.0));
    t.w.run(1.2);
    if t.w.app.account_menu {
        t.wrong.push("accounts: stays open".into());
        t.w.app.account_menu = false;
    }
    t.w.app.popup = Some(Popup::Help);
    t.opens("help", "Keyboard shortcuts", |_| {});

    // -------------------------------------------------------------- settings
    t.w.app.acts.push(Act::Settings);
    t.w.run(0.8);
    for tab in ["General", "Labels", "Inbox", "Accounts", "Filters and Blocked Addresses", "Notifications"] {
        // (the last one with that name: the left column has some of them, too)
        let p = t.w.seen().into_iter().filter(|x| x.0 == tab && x.1.top() < 200.0 && x.1.left() > 256.0).map(|x| x.1.center()).last().unwrap_or_else(|| panic!("no tab {tab}"));
        t.w.click(p);
        t.w.run(0.8);
        let name = tab.split(' ').next().unwrap().to_lowercase();
        t.shot(&format!("settings-{name}"));
        t.inside(&format!("settings-{name}"));
        for k in 0..5 {
            t.w.hover(pos2(size.0 / 2.0 + 60.0, size.1 / 2.0));
            let was = t.w.texts();
            t.w.wheel(-size.1 * 0.6);
            t.w.run(0.6);
            if t.w.texts() == was {
                break;
            }
            t.shot(&format!("settings-{name}-{}", k + 2));
            t.inside(&format!("settings-{name}-{}", k + 2));
        }
    }

    // -------------------------------------------------------------- reading
    t.go(Folder::All);
    t.w.tap("Weekend hike on Saturday?");
    t.w.run(1.2);
    t.shot("conversation");
    t.inside("conversation");
    let top = t.first(icon::MORE_V);
    t.opens("reader-more", "Filter messages like this", |w| w.click(top));
    let dots = t.below(icon::MORE_V, 120.0);
    t.opens("message-menu", "Show original", |w| w.click(dots));
    let p = t.w.seen().into_iter().filter(|x| x.0 == icon::SMILE).map(|x| x.1.center()).next().expect("reactions");
    t.w.click(p);
    t.w.run(0.8);
    t.shot("reactions");
    t.fits("reactions");
    t.w.key("Escape");
    t.w.run(1.2);
    if let Some(r) = t.w.seen().into_iter().filter(|x| x.0.starts_with("to ") && x.1.top() > 140.0).map(|x| x.1).last() {
        t.opens("details", "mailed-by:", |w| w.click(r.right_center() - vec2(6.0, 0.0)));
    }
    t.w.hover(pos2(size.0 * 0.7, size.1 * 0.6));
    t.w.wheel(-3000.0);
    t.w.run(0.6);
    t.w.tap("Reply");
    t.w.run(1.2);
    t.shot("reply");
    t.w.write("One line\nand another");
    t.w.run(0.5);
    t.shot("reply-written");
    let id = t.w.app.composes[0].id;
    t.w.app.do_compose(id, crate::write::Do::Discard);
    t.w.run(1.2);
    t.go(Folder::All);

    // -------------------------------------------------------------- writing
    t.w.tap("Compose");
    t.w.run(1.2);
    t.shot("compose");
    t.w.write("ma");
    t.w.run(0.6);
    t.shot("compose-people");
    t.w.key("Enter");
    t.w.write("dan");
    t.w.run(0.5);
    t.w.key("Enter");
    t.w.key("ctrl+shift+C");
    t.w.write("sam");
    t.w.run(0.5);
    t.w.key("Enter");
    t.w.key("ctrl+shift+B");
    t.w.write("someone.with.a.long.address@example.com, ");
    t.w.run(0.5);
    t.shot("compose-all-boxes");
    t.w.key("Tab");
    t.w.write("A subject that is long enough to have no room in a narrow window");
    t.w.key("Tab");
    t.w.write("Hello,\nthis is a line that goes on for a while, so that it wraps in the window.\n\nBye");
    t.w.run(0.6);
    t.shot("compose-written");
    let from = t.w.seen().into_iter().find(|x| x.0 == "From").map(|x| x.1.right_center() + vec2(40.0, 0.0)).expect("From");
    t.opens("from", "Alex", |w| w.click(from));
    let tools = t.w.app.composes[0].ui.tools.unwrap();
    let on_bar = |t: &Tour, k: &str| t.w.seen().into_iter().filter(|x| x.0 == k && tools.contains(x.1.center())).map(|x| x.1.center()).next();
    for (what, k, says) in [
        ("fonts", "Sans Serif", "Comic Sans MS"),
        ("sizes", icon::TEXT_SIZE, "Huge"),
        ("colors", icon::TEXT_COLOR, "Background color"),
        ("align", icon::ALIGN_LEFT, icon::ALIGN_CENTER),
        ("emoji", icon::SMILE, "Search"),
        ("compose-more", icon::MORE_V, "Plain text mode"),
        ("link", icon::LINK, "Type or paste a link"),
    ] {
        let Some(p) = on_bar(&t, k) else {
            if wide {
                t.wrong.push(format!("no {what} on the toolbar"));
            }
            continue;
        };
        t.opens(what, says, |w| w.click(p));
    }
    let send = t.w.app.composes[0].ui.tools.unwrap();
    let p = t.w.seen().into_iter().filter(|x| x.0 == "Send" && send.contains(x.1.center())).map(|x| x.1.right_center() + vec2(28.0, 0.0)).next();
    if let Some(p) = p {
        t.opens("send-options", "Schedule send", |w| w.click(p));
        t.w.click(p);
        t.w.run(0.6);
        t.opens("schedule", "Pick date & time", |w| w.tap("Schedule send"));
        t.w.click(p);
        t.w.run(0.6);
        t.w.tap("Schedule send");
        t.w.run(1.0);
        t.opens("schedule-pick", "Cancel", |w| w.tap("Pick date & time"));
    }
    if let Some(p) = on_bar(&t, icon::MORE_V) {
        t.w.click(p);
        t.w.run(0.6);
        t.opens("templates", "Save draft as template", |w| w.tap("Templates"));
    }
    // minimized, in full screen
    let p = t.first(icon::EXPAND);
    t.w.click(p);
    t.w.run(1.0);
    t.shot("compose-full");
    let p = t.first(icon::SHRINK);
    t.w.click(p);
    t.w.run(1.0);
    let p = t.first(icon::MINIMIZE);
    t.w.click(p);
    t.w.run(1.0);
    t.shot("compose-minimized");
    let id = t.w.app.composes[0].id;
    t.w.app.do_compose(id, crate::write::Do::Discard);
    t.w.run(1.2);
    t.shot("discarded");

    // -------------------------------------------------------------- dialogs
    let id = t.w.app.list().unwrap().threads[1].id.clone();
    t.w.app.filter_like(&[id]);
    t.w.run(0.8);
    t.shot("filter-from");
    if t.w.sees("Create filter") {
        t.w.tap("Create filter");
        t.w.run(0.8);
        t.shot("filter-what");
        t.fits("filter-what");
    }
    t.w.app.popup = None;
    t.w.run(1.2);
    for f in [SNOOZED, SCHEDULED, SPAM, TRASH, DRAFT, SENT] {
        t.go(Folder::Label(f.into()));
        t.shot(&format!("folder-{}", f.to_lowercase()));
        t.inside(&f.to_lowercase());
    }
    // the reading pane, and all inboxes
    t.w.app.s.reading_pane = true;
    t.go(Folder::Unified(String::new()));
    t.shot("all-inboxes");
    t.inside("all-inboxes");
    t.w.app.cursor = Some(1);
    t.w.key("Enter");
    t.w.run(1.2);
    t.shot("reading-pane");
    t.inside("reading-pane");
    assert!(t.wrong.is_empty(), "{:#?}", t.wrong);
}

#[test]
fn dark() {
    tour("dark", (1400.0, 880.0), |s| (s.theme, s.colors) = (ThemePref::Dark, "grape".into()));
}

#[test]
fn light() {
    tour("light", (1100.0, 700.0), |s| (s.theme, s.colors) = (ThemePref::Light, "peach".into()));
}

#[test]
fn small() {
    tour("small", (760.0, 560.0), |s| (s.theme, s.colors) = (ThemePref::Dark, "afterglow".into()));
}
