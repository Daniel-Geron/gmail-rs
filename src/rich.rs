//! Bold, italic, underline, links and lists for the message being written.
//!
//! The text itself stays a plain `String` (what the text box edits). Next to it goes one
//! number per character: which styles it has, plus which link it belongs to. After every edit
//! the numbers are lined up with the new text again ([`Rich::edited`]).

use crate::html::{El, Node, escape};
use serde::{Deserialize, Serialize};

pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 2;
pub const UNDERLINE: u16 = 4;
pub const STRIKE: u16 = 8;
/// a character of a list item's "  • " or "  1. "
pub const LIST: u16 = 16;
const STYLES: u16 = BOLD | ITALIC | UNDERLINE | STRIKE;
const LINK_SHIFT: u32 = 5;

const BULLET: &str = "  • ";

/// The styles of a text, one entry per character.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rich {
    pub at: Vec<u16>,
    pub links: Vec<String>,
    /// styles switched on or off with nothing selected: what's typed next gets them
    pub typing: Option<u16>,
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// Char ranges of the lines of `c` (without the newlines).
fn lines(c: &[char]) -> Vec<(usize, usize)> {
    let mut v = vec![];
    let mut start = 0;
    for (i, ch) in c.iter().enumerate() {
        if *ch == '\n' {
            v.push((start, i));
            start = i + 1;
        }
    }
    v.push((start, c.len()));
    v
}

/// How many characters at the start of the line are its list marker, and whether it's numbered.
fn marker(c: &[char], at: &[u16], (a, b): (usize, usize)) -> Option<(usize, bool)> {
    let n = (a..b).take_while(|&i| at[i] & LIST != 0).count();
    if n == 0 {
        return None;
    }
    let s: String = c[a..a + n].iter().collect();
    if s == BULLET {
        return Some((n, false));
    }
    let num = s.strip_prefix("  ").and_then(|s| s.strip_suffix(". "))?;
    (!num.is_empty() && num.chars().all(|x| x.is_ascii_digit())).then_some((n, true))
}

fn number(k: usize) -> String {
    format!("  {k}. ")
}

impl Rich {
    pub fn link_at(&self, i: usize) -> Option<&str> {
        let k = (*self.at.get(i)? >> LINK_SHIFT) as usize;
        if k == 0 { None } else { self.links.get(k - 1).map(|s| s.as_str()) }
    }

    pub fn is_plain(&self) -> bool {
        self.at.iter().all(|a| *a == 0)
    }

    /// The numbers for `new`, given that they fit `old`. `cursor`: where the cursor is now (the
    /// end of what was typed), which settles where in "aaa" an "a" was added.
    pub fn mapped(&self, old: &str, new: &str, cursor: Option<usize>) -> Vec<u16> {
        let (o, n) = (chars(old), chars(new));
        let mut at = self.at.clone();
        at.resize(o.len(), 0);
        if o == n {
            return at;
        }
        let most = o.len().min(n.len());
        let ends = |after: usize| {
            let tail = (0..after.min(most)).take_while(|&k| o[o.len() - 1 - k] == n[n.len() - 1 - k]).count();
            (tail, (0..most - tail).take_while(|&k| o[k] == n[k]).count())
        };
        let (mut tail, mut head) = ends(most);
        if let Some(c) = cursor {
            // the cursor may also be elsewhere (after undo): only if it explains as much
            let (t, h) = ends(n.len().saturating_sub(c));
            if t + h >= tail + head {
                (tail, head) = (t, h);
            }
        }
        let added = n.len() - tail - head;
        // new text continues what's before it, but not links or list markers
        let before = if head > 0 && o[head - 1] != '\n' { at[head - 1] & STYLES } else { at.get(head).filter(|_| o.get(head).is_some_and(|c| *c != '\n')).map_or(0, |a| a & STYLES) };
        let before = if head > 0 && at[head - 1] & LIST != 0 { at.get(head).filter(|_| o.get(head).is_some_and(|c| *c != '\n')).map_or(0, |a| a & STYLES) } else { before };
        // typing inside a link keeps it one link
        let inside = head > 0 && head < o.len() && at[head - 1] >> LINK_SHIFT != 0 && at[head - 1] >> LINK_SHIFT == at[head] >> LINK_SHIFT;
        let link = if inside { at[head] & !(STYLES | LIST) } else { 0 };
        let fill = self.typing.unwrap_or(before) | link;
        let mut out = at[..head].to_vec();
        out.extend(std::iter::repeat_n(fill, added));
        out.extend_from_slice(&at[o.len() - tail..]);
        out
    }

    /// Call after the text box changed `text` (it was `old`). Keeps the styles on their
    /// characters, continues lists on Enter, and renumbers them. Returns the new cursor if it
    /// had to move.
    pub fn edited(&mut self, old: &str, text: &mut String, cursor: Option<usize>) -> Option<usize> {
        if old == text {
            return None;
        }
        let enter = cursor.is_some_and(|c| {
            let (o, n) = (old.chars().count(), text.chars().count());
            n == o + 1 && c > 0 && text.chars().nth(c - 1) == Some('\n')
        });
        self.at = self.mapped(old, text, cursor);
        if text.is_empty() {
            self.links.clear();
        }
        let typed = cursor.filter(|_| text.chars().count() > old.chars().count());
        if typed.is_some() && !enter {
            self.typing = None;
        }
        if self.at.iter().all(|a| a & LIST == 0) {
            return None;
        }
        let mut c = chars(text);
        let mut cur = cursor.unwrap_or(0);
        if enter {
            let nl = cur - 1;
            let start = c[..nl].iter().rposition(|x| *x == '\n').map_or(0, |p| p + 1);
            if let Some((n, _)) = marker(&c, &self.at, (start, nl)) {
                if start + n == nl {
                    // Enter on an empty item ends the list
                    c.drain(start..=nl);
                    self.at.drain(start..=nl);
                    cur = start;
                } else {
                    let m: Vec<char> = c[start..start + n].to_vec();
                    self.at.splice(cur..cur, std::iter::repeat_n(LIST, n));
                    c.splice(cur..cur, m);
                    cur += n;
                }
            }
        }
        self.tidy(&mut c, &mut cur);
        *text = c.into_iter().collect();
        cursor.filter(|k| *k != cur).map(|_| cur)
    }

    /// Drops list markers that were cut into, and counts numbered lists from 1.
    fn tidy(&mut self, c: &mut Vec<char>, cur: &mut usize) {
        let mut k = 0;
        let mut i = 0;
        loop {
            let ls = lines(c);
            let Some(&(a, b)) = ls.get(i) else { break };
            i += 1;
            let lead = (a..b).take_while(|&j| self.at[j] & LIST != 0).count();
            for j in a + lead..b {
                self.at[j] &= !LIST;
            }
            if b < self.at.len() {
                self.at[b] &= !LIST; // the newline
            }
            match marker(c, &self.at, (a, b)) {
                Some((n, true)) => {
                    k += 1;
                    let want = chars(&number(k));
                    if c[a..a + n] != want[..] {
                        self.swap(c, cur, a, n, &want);
                    }
                }
                Some(_) => k = 0,
                None => {
                    k = 0;
                    if lead > 0 {
                        self.swap(c, cur, a, lead, &[]);
                    }
                }
            }
        }
    }

    /// Replaces `n` characters at `a` with the marker `with`.
    fn swap(&mut self, c: &mut Vec<char>, cur: &mut usize, a: usize, n: usize, with: &[char]) {
        c.splice(a..a + n, with.iter().copied());
        self.at.splice(a..a + n, std::iter::repeat_n(LIST, with.len()));
        if *cur >= a + n {
            *cur = *cur + with.len() - n;
        } else if *cur > a {
            *cur = a + with.len();
        }
    }

    /// Switches a style on or off for the selected characters, or for what's typed next.
    pub fn toggle(&mut self, style: u16, sel: (usize, usize)) {
        let (a, b) = (sel.0.min(self.at.len()), sel.1.min(self.at.len()));
        if a >= b {
            self.typing = Some(self.style_at(a) ^ style);
            return;
        }
        let on = !self.at[a..b].iter().filter(|x| **x & LIST == 0).all(|x| x & style != 0);
        for x in self.at[a..b].iter_mut().filter(|x| **x & LIST == 0) {
            if on { *x |= style } else { *x &= !style }
        }
    }

    /// The styles at a cursor (what typing there gives).
    pub fn style_at(&self, i: usize) -> u16 {
        self.typing.unwrap_or_else(|| if i > 0 { self.at.get(i - 1).copied().unwrap_or(0) } else { self.at.first().copied().unwrap_or(0) } & STYLES)
    }

    /// The styles shown as "on" in the toolbar.
    pub fn active(&self, sel: (usize, usize)) -> u16 {
        let (a, b) = (sel.0.min(self.at.len()), sel.1.min(self.at.len()));
        if a >= b {
            return self.style_at(a);
        }
        self.at[a..b].iter().filter(|x| **x & LIST == 0).fold(STYLES, |m, x| m & x)
    }

    /// Takes every style and link off the selection.
    pub fn clear(&mut self, sel: (usize, usize)) {
        let (a, b) = (sel.0.min(self.at.len()), sel.1.min(self.at.len()));
        for x in &mut self.at[a..b] {
            *x &= LIST;
        }
        self.typing = Some(0);
    }

    /// The whole link around `i`: (start, end, address).
    pub fn link_span(&self, i: usize) -> Option<(usize, usize, String)> {
        let i = if self.link_at(i).is_some() { i } else { i.checked_sub(1)? };
        let url = self.link_at(i)?.to_string();
        let k = self.at[i] >> LINK_SHIFT;
        let a = (0..=i).rev().take_while(|&j| self.at[j] >> LINK_SHIFT == k).last()?;
        let b = (i..self.at.len()).take_while(|&j| self.at[j] >> LINK_SHIFT == k).last()? + 1;
        Some((a, b, url))
    }

    /// Puts `label`, linked to `url`, in place of the characters `sel` (no url: just the text).
    /// Returns the cursor after it.
    pub fn set_link(&mut self, text: &mut String, sel: (usize, usize), label: &str, url: &str) -> usize {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (a, b) = (sel.0.min(c.len()), sel.1.min(c.len()));
        let style = if a < b { self.at[a] & STYLES } else { self.style_at(a) };
        let k = if url.is_empty() {
            0
        } else {
            self.links.push(url.to_string());
            self.links.len() as u16
        };
        let l = chars(&label.replace('\n', " "));
        self.at.splice(a..b, std::iter::repeat_n(style | k << LINK_SHIFT, l.len()));
        let end = a + l.len();
        c.splice(a..b, l);
        *text = c.into_iter().collect();
        end
    }

    /// Makes the selected lines a list, or plain lines again. Returns the new selection.
    pub fn toggle_list(&mut self, text: &mut String, sel: (usize, usize), numbered: bool) -> (usize, usize) {
        let mut c = chars(text);
        self.at.resize(c.len(), 0);
        let (mut s, mut e) = (sel.0.min(c.len()), sel.1.min(c.len()));
        let hit = |l: &(usize, usize), s: usize, e: usize| l.0 <= e && l.1 >= s;
        let all = lines(&c).iter().filter(|l| hit(l, s, e)).all(|l| marker(&c, &self.at, *l).is_some_and(|m| m.1 == numbered));
        let picked: Vec<usize> = lines(&c).iter().enumerate().filter(|(_, l)| hit(l, s, e)).map(|(i, _)| i).collect();
        let want = chars(&if all { String::new() } else if numbered { number(1) } else { BULLET.to_string() });
        for i in picked {
            let l = lines(&c)[i];
            let n = marker(&c, &self.at, l).map_or(0, |m| m.0);
            let mut other = e;
            self.swap(&mut c, &mut other, l.0, n, &want);
            let mut first = s;
            if first >= l.0 + n {
                first = first + want.len() - n;
            }
            (s, e) = (first, other.max(first));
        }
        let mut cur = e;
        self.tidy(&mut c, &mut cur);
        *text = c.into_iter().collect();
        (s.min(cur), cur)
    }

    /// The text as Gmail's composer would write it.
    pub fn html(&self, text: &str) -> String {
        let c = chars(text);
        let mut at = self.at.clone();
        at.resize(c.len(), 0);
        let mut out = String::new();
        let mut list: Option<bool> = None;
        for (a, b) in lines(&c) {
            let m = marker(&c, &at, (a, b));
            let kind = m.map(|m| m.1);
            if kind != list {
                match list {
                    Some(true) => out.push_str("</ol>"),
                    Some(false) => out.push_str("</ul>"),
                    None => {}
                }
                match kind {
                    Some(true) => out.push_str("<ol>"),
                    Some(false) => out.push_str("<ul>"),
                    None => {}
                }
                list = kind;
            }
            let a = a + m.map_or(0, |m| m.0);
            let line: String = c[a..b].iter().collect();
            let dir = if crate::bidi::starts_rtl(&line) { " dir=\"rtl\"" } else { "" };
            let inner = if line.trim().is_empty() { "<br>".to_string() } else { self.line(&c[a..b], &at[a..b]) };
            match kind {
                Some(_) => out.push_str(&format!("<li{dir} style=\"margin-left:15px\">{inner}</li>")),
                None => out.push_str(&format!("<div{dir}>{inner}</div>")),
            }
        }
        match list {
            Some(true) => out.push_str("</ol>"),
            Some(false) => out.push_str("</ul>"),
            None => {}
        }
        out
    }

    fn line(&self, c: &[char], at: &[u16]) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < c.len() {
            let a = at[i] & !LIST;
            let n = at[i..].iter().take_while(|x| **x & !LIST == a).count();
            let s: String = c[i..i + n].iter().collect();
            let url = self.links.get(((a >> LINK_SHIFT) as usize).wrapping_sub(1));
            let mut h = match url {
                Some(u) => format!("<a href=\"{}\">{}</a>", escape(u), crate::mime::spaces_html(&s, i == 0)),
                None => crate::mime::line_html(&s, i == 0),
            };
            for (bit, tag) in [(STRIKE, "strike"), (UNDERLINE, "u"), (ITALIC, "i"), (BOLD, "b")] {
                if a & bit != 0 {
                    h = format!("<{tag}>{h}</{tag}>");
                }
            }
            out.push_str(&h);
            i += n;
        }
        out
    }

    /// The text for mail programs that show no HTML: links get their address after them.
    pub fn plain(&self, text: &str) -> String {
        if self.links.is_empty() {
            return text.to_string();
        }
        let c = chars(text);
        let mut out = String::new();
        for i in 0..c.len() {
            out.push(c[i]);
            let k = self.at.get(i).map_or(0, |a| a >> LINK_SHIFT);
            if k != 0 && self.at.get(i + 1).map_or(0, |a| a >> LINK_SHIFT) != k {
                let (a, b, url) = self.link_span(i).unwrap_or((i, i + 1, String::new()));
                let label: String = c[a..b].iter().collect();
                if !url.is_empty() && url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("mailto:").trim_end_matches('/') != label.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/') {
                    out.push_str(&format!(" <{url}>"));
                }
            }
        }
        out
    }
}

/// Reads a saved draft's HTML back into text and styles.
pub fn from_html(html: &str) -> (String, Rich) {
    let doc = crate::html::parse(html);
    let mut r = Reader::default();
    r.kids(&doc.root, 0, false);
    while r.text.last() == Some(&'\n') {
        r.text.pop();
        r.rich.at.pop();
    }
    (r.text.into_iter().map(|c| if c == '\u{a0}' { ' ' } else { c }).collect(), r.rich)
}

#[derive(Default)]
struct Reader {
    text: Vec<char>,
    rich: Rich,
    /// the current line has something on it
    filled: bool,
    /// a block ended: the next content starts a new line
    pending: bool,
    lists: Vec<(bool, usize)>,
}

impl Reader {
    fn put(&mut self, ch: char, at: u16) {
        if self.pending {
            self.pending = false;
            self.text.push('\n');
            self.rich.at.push(0);
        }
        self.text.push(ch);
        self.rich.at.push(at);
    }

    fn edge(&mut self) {
        if self.filled {
            self.pending = true;
            self.filled = false;
        }
    }

    fn kids(&mut self, el: &El, at: u16, pre: bool) {
        for n in &el.kids {
            match n {
                Node::Text(t) => {
                    for ch in t.chars() {
                        let ws = matches!(ch, ' ' | '\t' | '\r' | '\n');
                        if ws && !pre {
                            if self.filled && self.text.last() != Some(&' ') {
                                self.put(' ', at);
                            }
                        } else if ch == '\n' {
                            self.put('\n', 0);
                            self.filled = false;
                        } else {
                            // stays apart from ordinary spaces (those collapse) until the end
                            self.put(ch, at);
                            self.filled = true;
                        }
                    }
                }
                Node::El(e) => self.el(e, at, pre),
            }
        }
    }

    fn el(&mut self, e: &El, at: u16, pre: bool) {
        let mut a = at;
        match e.tag.as_str() {
            "br" => {
                self.put('\n', 0);
                self.filled = false;
                return;
            }
            "style" | "script" | "head" | "title" => return,
            "b" | "strong" => a |= BOLD,
            "i" | "em" => a |= ITALIC,
            "u" | "ins" => a |= UNDERLINE,
            "s" | "strike" | "del" => a |= STRIKE,
            "a" => {
                if let Some(h) = e.attr("href").filter(|h| !h.is_empty()) {
                    // a typed address became a link when it was saved; it will again
                    let label = text_of(e);
                    if h != label && h != format!("http://{label}") && h != format!("mailto:{label}") && self.rich.links.len() < 2000 {
                        self.rich.links.push(h.to_string());
                        a |= (self.rich.links.len() as u16) << LINK_SHIFT;
                    }
                }
            }
            _ => {}
        }
        for crate::html::Decl { name: k, value: v, .. } in crate::html::parse_decls(e.attr("style").unwrap_or("")) {
            match k.as_str() {
                "font-weight" if v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600) => a |= BOLD,
                "font-style" if v == "italic" => a |= ITALIC,
                "text-decoration" | "text-decoration-line" => {
                    if v.contains("underline") && e.tag != "a" {
                        a |= UNDERLINE;
                    }
                    if v.contains("line-through") {
                        a |= STRIKE;
                    }
                }
                _ => {}
            }
        }
        let list = matches!(e.tag.as_str(), "ul" | "ol");
        let block = list || matches!(e.tag.as_str(), "div" | "p" | "li" | "blockquote" | "table" | "tr" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "center" | "section" | "hr");
        if block {
            self.edge();
        }
        if list {
            self.lists.push((e.tag == "ol", 0));
        }
        if e.tag == "li" {
            let m = match self.lists.last_mut() {
                Some((true, k)) => {
                    *k += 1;
                    number(*k)
                }
                _ => BULLET.to_string(),
            };
            for ch in m.chars() {
                self.put(ch, LIST);
            }
        }
        self.kids(e, a, pre || e.tag == "pre");
        if e.tag == "li" && !self.filled && self.text.last() == Some(&' ') {
            self.filled = true; // an empty item still takes a line
        }
        if list {
            self.lists.pop();
        }
        if block {
            self.edge();
        }
    }
}

fn text_of(e: &El) -> String {
    e.kids
        .iter()
        .map(|n| match n {
            Node::Text(t) => t.clone(),
            Node::El(e) => text_of(e),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types `s` at `pos` the way the text box would.
    fn typed(r: &mut Rich, t: &mut String, pos: usize, s: &str) -> usize {
        let mut cur = pos;
        for ch in s.chars() {
            let old = t.clone();
            let mut c = chars(t);
            c.insert(cur, ch);
            *t = c.into_iter().collect();
            cur += 1;
            if let Some(k) = r.edited(&old, t, Some(cur)) {
                cur = k;
            }
        }
        cur
    }

    fn deleted(r: &mut Rich, t: &mut String, pos: usize) -> usize {
        let old = t.clone();
        let mut c = chars(t);
        c.remove(pos - 1);
        *t = c.into_iter().collect();
        r.edited(&old, t, Some(pos - 1)).unwrap_or(pos - 1)
    }

    #[test]
    fn styles_follow_the_text() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "hello world");
        r.toggle(BOLD, (6, 11));
        typed(&mut r, &mut t, 0, "oh ");
        assert_eq!(r.html(&t), "<div>oh hello <b>world</b></div>");
        // typing goes on in bold at its end, and a style can be switched off for new text
        let end = t.chars().count();
        let end = typed(&mut r, &mut t, end, "s");
        r.toggle(BOLD, (end, end));
        typed(&mut r, &mut t, end, "!");
        assert_eq!(r.html(&t), "<div>oh hello <b>worlds</b>!</div>");
        // toggling a selection that's all bold takes it off
        r.toggle(BOLD, (9, 15));
        assert_eq!(r.html(&t), "<div>oh hello worlds!</div>");
        assert_eq!(r.at.len(), t.chars().count());
    }

    #[test]
    fn repeated_letters_use_the_cursor() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "aaaa");
        r.toggle(BOLD, (2, 4));
        typed(&mut r, &mut t, 1, "a");
        assert_eq!(r.html(&t), "<div>aaa<b>aa</b></div>");
    }

    #[test]
    fn lists() {
        let (mut r, mut t) = (Rich::default(), String::new());
        let c = typed(&mut r, &mut t, 0, "milk");
        let (_, c) = r.toggle_list(&mut t, (c, c), false);
        assert_eq!(t, "  • milk");
        let c = typed(&mut r, &mut t, c, "\neggs");
        assert_eq!(r.html(&t), "<ul><li style=\"margin-left:15px\">milk</li><li style=\"margin-left:15px\">eggs</li></ul>");
        // Enter on an empty item ends the list
        let c = typed(&mut r, &mut t, c, "\n\ndone");
        assert_eq!(t, "  • milk\n  • eggs\ndone");
        assert_eq!(c, t.chars().count());
        // numbered, and renumbered when one goes
        let n = t.chars().count();
        r.toggle_list(&mut t, (0, n), true);
        assert_eq!(t, "  1. milk\n  2. eggs\n  3. done");
        assert_eq!(r.at.len(), t.chars().count());
        // Backspace right after the number makes it a plain line and restarts the count
        let pos = "  1. milk\n  2. ".chars().count();
        let c = deleted(&mut r, &mut t, pos);
        assert_eq!(t, "  1. milk\neggs\n  1. done");
        assert_eq!(c, 10);
    }

    #[test]
    fn typed_dashes_and_numbers_stay_text() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "1. one\n- two");
        assert_eq!(r.html(&t), "<div>1. one</div><div>- two</div>");
    }

    #[test]
    fn links() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "see here now");
        r.set_link(&mut t, (4, 8), "this page", "https://example.com/?a=1&b=2");
        assert_eq!(r.html(&t), "<div>see <a href=\"https://example.com/?a=1&amp;b=2\">this page</a> now</div>");
        assert_eq!(r.plain(&t), "see this page <https://example.com/?a=1&b=2> now");
        assert_eq!(r.link_span(6).unwrap().0, 4);
        // text added after the link isn't part of it
        let end = t.chars().count() - 4;
        typed(&mut r, &mut t, end, "!");
        assert!(r.html(&t).contains("</a>! now"));
    }

    #[test]
    fn drafts_come_back_the_same() {
        let (mut r, mut t) = (Rich::default(), String::new());
        typed(&mut r, &mut t, 0, "Hi Dana,\n\nשלום עולם bold  two\nsee www.google.com ok\nitem\nlast");
        r.toggle(BOLD, (20, 24));
        r.toggle(ITALIC | UNDERLINE, (0, 2));
        let n = t.chars().count();
        r.toggle_list(&mut t, (n - 9, n), true);
        r.set_link(&mut t, (3, 7), "Dana", "https://dana.example");
        let html = r.html(&t);
        let (t2, r2) = from_html(&html);
        assert_eq!(t2, t);
        assert_eq!(r2.html(&t2), html);
        // a draft written in Gmail itself
        let (t, r) = from_html("<div dir=\"ltr\">one<div><br></div><div><b>two</b>&nbsp; x</div><ul><li>a</li><li>b</li></ul></div>");
        assert_eq!(t, "one\n\ntwo  x\n  • a\n  • b");
        assert_eq!(r.at[5] & BOLD, BOLD);
    }
}
