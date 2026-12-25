//! Undo and redo for the message being written, its looks included (the text box's own undo only
//! knows letters).

use crate::rich::Rich;
use std::sync::Arc;

/// The text at one moment.
#[derive(Clone, Debug)]
pub struct Step {
    pub body: String,
    pub rich: Rich,
    /// (where the cursor is, the other end of the selection)
    pub cursor: (usize, usize),
}

impl Step {
    fn is(&self, body: &str, rich: &Rich) -> bool {
        self.body == body && self.rich.at == rich.at && self.rich.end == rich.end && self.rich.links == rich.links
    }

    fn size(&self) -> usize {
        self.body.len() + self.rich.at.len() * 8 + 64
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Typed,
    Deleted,
    Other,
}

/// (shared by the copies of a message: only one of them is ever written in)
#[derive(Clone, Default)]
pub struct History(Arc<Steps>);

#[derive(Clone, Default)]
struct Steps {
    back: Vec<Step>,
    ahead: Vec<Step>,
    now: Option<Step>,
    /// the last change: what it was, when, and how much was typed since the last step
    last: Option<(Kind, f64, usize)>,
}

/// More than enough, and little enough for a long mail. (With a long one under it that's answered
/// every step has all of that, too.)
const MOST: usize = 24 * 1024 * 1024;

impl History {
    /// Call with the text as it is now, every frame. `t`: the time in seconds.
    pub fn note(&mut self, body: &str, rich: &Rich, cursor: (usize, usize), t: f64) {
        if !self.0.now.as_ref().is_some_and(|n| n.cursor == cursor && n.is(body, rich)) {
            Arc::make_mut(&mut self.0).note(body, rich, cursor, t);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.0.back.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.0.ahead.is_empty()
    }

    /// The text as it was before the last change.
    pub fn undo(&mut self) -> Option<Step> {
        self.can_undo().then(|| Arc::make_mut(&mut self.0).go(true)).flatten()
    }

    pub fn redo(&mut self) -> Option<Step> {
        self.can_redo().then(|| Arc::make_mut(&mut self.0).go(false)).flatten()
    }

    /// Does the same to the text at every moment: the mail that's answered came into it or went
    /// out of it, and that's nothing to undo.
    pub fn each(&mut self, change: impl FnMut(&mut Step)) {
        let s = Arc::make_mut(&mut self.0);
        s.back.iter_mut().chain(&mut s.ahead).chain(&mut s.now).for_each(change);
    }
}

impl Steps {
    fn note(&mut self, body: &str, rich: &Rich, cursor: (usize, usize), t: f64) {
        let Some(now) = &mut self.now else {
            self.now = Some(Step { body: body.to_string(), rich: rich.clone(), cursor });
            return;
        };
        if now.is(body, rich) {
            if now.cursor != cursor {
                now.cursor = cursor;
                // typing somewhere else is something else
                self.last = None;
            }
            return;
        }
        let (was, is) = (now.body.chars().count(), body.chars().count());
        let kind = match () {
            _ if cursor.0 != cursor.1 => Kind::Other,
            _ if is == was + 1 && cursor.0 == now.cursor.0 + 1 && now.cursor.0 == now.cursor.1 => Kind::Typed,
            _ if is + 1 == was && now.cursor.0 == now.cursor.1 && (cursor.0 + 1 == now.cursor.0 || cursor.0 == now.cursor.0) => Kind::Deleted,
            _ => Kind::Other,
        };
        let typed = (kind == Kind::Typed).then(|| body.chars().nth(cursor.0 - 1)).flatten();
        let (joins, count) = match self.last {
            // a burst of typing is one step, but not a whole paragraph of it
            Some((k, at, n)) if k == kind && kind != Kind::Other && t - at < 1.5 => (typed != Some('\n') && (n < 30 || typed.is_some_and(|c| !c.is_whitespace())) && n < 80, n + 1),
            _ => (false, 1),
        };
        let new = Step { body: body.to_string(), rich: rich.clone(), cursor };
        let old = std::mem::replace(now, new);
        if !joins {
            self.back.push(old);
            let mut size: usize = self.back.iter().map(Step::size).sum();
            while size > MOST || self.back.len() > 300 {
                size -= self.back.remove(0).size();
            }
        }
        self.ahead.clear();
        self.last = Some((kind, t, if joins { count } else { 1 }));
    }

    fn go(&mut self, back: bool) -> Option<Step> {
        let (from, to) = if back { (&mut self.back, &mut self.ahead) } else { (&mut self.ahead, &mut self.back) };
        let step = from.pop()?;
        to.extend(self.now.replace(step.clone()));
        self.last = None;
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich::BOLD;

    #[test]
    fn steps_back_and_ahead() {
        let mut h = History::default();
        let mut r = Rich::default();
        let mut t = String::new();
        let mut at = 0.0;
        h.note(&t, &r, (0, 0), at);
        for c in "hello".chars() {
            let old = t.clone();
            t.push(c);
            let end = t.chars().count();
            r.edited(&old, &mut t, Some(end));
            at += 0.1;
            h.note(&t, &r, (t.len(), t.len()), at);
        }
        // selecting it isn't a change, making it bold is
        h.note(&t, &r, (5, 0), at + 1.0);
        r.toggle(&t, BOLD, (0, 5));
        h.note(&t, &r, (5, 0), at + 2.0);
        assert_eq!(h.0.back.len(), 2);
        let s = h.undo().unwrap();
        assert_eq!((s.body.as_str(), s.rich.at[0] & BOLD, s.cursor), ("hello", 0, (5, 0)));
        // (what's shown then is what was asked for: nothing new)
        h.note(&s.body, &s.rich, s.cursor, at + 3.0);
        assert!(h.can_redo());
        // the typing was one step
        assert_eq!(h.undo().unwrap().body, "");
        assert!(!h.can_undo() && h.undo().is_none());
        assert_eq!(h.redo().unwrap().body, "hello");
        let s = h.redo().unwrap();
        assert_eq!(s.rich.at[0] & BOLD, BOLD);
        // something else instead: nothing to redo any more
        h.undo();
        h.note("other", &Rich::default(), (5, 5), at + 4.0);
        assert!(!h.can_redo());
    }

    #[test]
    fn pauses_and_new_lines_start_a_step() {
        let mut h = History::default();
        let r = Rich::default();
        let mut t = String::new();
        h.note(&t, &r, (0, 0), 0.0);
        for (c, at) in [('a', 1.0), ('b', 1.2), ('c', 9.0), ('\n', 9.1), ('d', 9.2)] {
            t.push(c);
            let r = Rich { at: vec![0; t.len()], ..Default::default() };
            h.note(&t, &r, (t.len(), t.len()), at);
        }
        let mut seen = vec![];
        while let Some(s) = h.undo() {
            seen.push(s.body);
        }
        assert_eq!(seen, ["abc", "ab", ""]);
    }
}
