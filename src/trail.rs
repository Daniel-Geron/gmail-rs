//! Back and forward through what was looked at, as a browser's buttons do it with Gmail: the
//! mouse's side buttons, and Alt with an arrow.

use crate::app::{App, Page};
use crate::mail::Folder;

#[derive(Clone, PartialEq, Debug)]
struct Place {
    acct: String,
    folder: Folder,
    page: usize,
    open: Option<String>,
    settings: bool,
}

/// A place, and the account one was in then (see [`App::visit`]).
#[derive(Clone, Debug)]
struct Stop {
    at: Place,
    home: String,
}

#[derive(Default)]
pub struct Trail {
    here: Option<Stop>,
    back: Vec<Stop>,
    ahead: Vec<Stop>,
}

impl App {
    fn place(&self) -> Option<Place> {
        // (in the combined inbox the account changes with the conversation that's open)
        let i = if self.folder.is_unified() { self.home_cur } else { self.cur };
        let page = if self.folder.is_unified() { self.merged.page } else { self.list().map_or(0, |l| l.asked.0) };
        Some(Place { acct: self.accts.get(i)?.info.email.clone(), folder: self.folder.clone(), page, open: self.open.clone(), settings: self.page == Page::Settings })
    }

    fn stop(&self) -> Option<Stop> {
        Some(Stop { at: self.place()?, home: self.accts.get(self.home_cur)?.info.email.clone() })
    }

    /// Takes note of where one has come to, however that was. Once a frame.
    pub fn note_place(&mut self) {
        let now = self.stop();
        let same = now.as_ref().map(|s| &s.at) == self.trail.here.as_ref().map(|s| &s.at);
        let was = std::mem::replace(&mut self.trail.here, now);
        if let Some(was) = was.filter(|_| !same) {
            self.trail.back.push(was);
            let n = self.trail.back.len();
            self.trail.back.drain(..n.saturating_sub(100));
            self.trail.ahead.clear();
        }
    }

    /// Goes back to where one was before, or forward again.
    pub fn travel(&mut self, forward: bool) {
        loop {
            let t = &mut self.trail;
            let Some(p) = (if forward { &mut t.ahead } else { &mut t.back }).pop() else { return };
            // (its account may have been signed out)
            let Some(i) = self.idx_of(&p.at.acct) else { continue };
            let was = self.trail.here.take();
            if let Some(home) = self.idx_of(&p.home) {
                self.live_in(home);
            }
            self.show_place(i, &p.at);
            self.trail.here = self.stop();
            if let Some(w) = was {
                if forward { &mut self.trail.back } else { &mut self.trail.ahead }.push(w);
            }
            return;
        }
    }

    fn show_place(&mut self, i: usize, p: &Place) {
        if self.place().is_none_or(|a| (&a.acct, &a.folder, a.page) != (&p.acct, &p.folder, p.page)) {
            self.show(i, p.folder.clone(), Some(p.page));
            if p.folder.is_unified() || i == self.home_cur {
                self.note_inbox(&p.folder);
            }
        }
        self.page = if p.settings { Page::Settings } else { Page::Mail };
        match &p.open {
            Some(id) if self.open.as_ref() != Some(id) => self.open_thread(&id.clone()),
            Some(_) => {}
            None => self.open = None,
        }
        if p.settings {
            self.page = Page::Settings;
        }
    }
}
