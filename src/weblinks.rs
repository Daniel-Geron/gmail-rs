//! Web and mail addresses that are only written out in a text. As in Gmail they become links, in
//! the mails that come and in those that are written.

use std::ops::Range;

/// Ends of a web address that's written without "www." or "https://" ("example.com/page"): the
/// common ones, but none that's a word or the end of a file's name, too.
const ENDS: [&str; 32] = [
    "com", "net", "org", "edu", "gov", "mil", "info", "biz", "io", "app", "dev", "co", "eu", "il", "uk", "de", "fr", "nl", "ch", "ca", "ru", "pl", "cz", "se", "dk", "fi", "gr", "jp", "cn", "kr", "au", "br",
];

/// The addresses in a text: where they are (in bytes), and where they lead.
pub fn find(text: &str) -> Vec<(Range<usize>, String)> {
    let mut out = vec![];
    let ends = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '“' | '”' | '„' | '«' | '»' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    for word in text.split(ends).filter(|w| w.contains('.') || w.contains("://")) {
        let from = word.as_ptr() as usize - text.as_ptr() as usize;
        in_word(word, &mut |r, to| out.push((from + r.start..from + r.end, to)));
    }
    out
}

fn in_word(w: &str, put: &mut dyn FnMut(Range<usize>, String)) {
    let low = w.to_ascii_lowercase();
    let free = |k: usize| !w[..k].ends_with(|c: char| c.is_ascii_alphanumeric());
    // with all that belongs to it: up to the end of the word
    let start = ["https://", "http://", "ftp://", "www."].iter().filter_map(|p| low.match_indices(p).map(|m| m.0).find(|k| free(*k))).min();
    if let Some(k) = start {
        let link = trimmed(&w[k..]);
        let host = link.split_once("://").map_or(link, |x| x.1);
        let www = low[k..].starts_with("www.");
        if host.starts_with(|c: char| c.is_alphanumeric() || c == '[') && (!www || link.len() > 5 && link[4..].contains('.')) {
            put(k..k + link.len(), if www { format!("http://{link}") } else { link.into() });
        }
        return;
    }
    // names of computers: "x.com", and what's around them
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    let mut at = 0;
    while let Some(k) = w[at..].find(part) {
        let from = at + k;
        let len = w[from..].find(|c| !part(c)).unwrap_or(w.len() - from);
        at = from + len;
        let run = &w[from..at];
        if w[at..].starts_with('@') {
            // (it's what's before the @)
            continue;
        }
        let name = run.trim_end_matches(['.', '-']);
        let last = name.rsplit('.').next().unwrap_or("");
        let whole = |n: &str| n.contains('.') && n.split('.').all(|p| !p.is_empty() && !p.starts_with('-') && !p.ends_with('-'));
        if w[..from].ends_with('@') {
            let user = |c: char| c.is_ascii_alphanumeric() || "._%+-'".contains(c);
            let left = &w[..from - 1];
            let start = left.rfind(|c| !user(c)).map_or(0, |k| k + left[k..].chars().next().map_or(1, char::len_utf8));
            let start = start + left[start..].find(|c: char| c.is_ascii_alphanumeric()).unwrap_or(0);
            let named = !left[start..].is_empty() && !left.ends_with('.');
            if named && whole(name) && last.len() >= 2 && last.bytes().all(|b| b.is_ascii_alphabetic()) {
                put(start..from + name.len(), format!("mailto:{}", &w[start..from + name.len()]));
            }
            continue;
        }
        let start = from + (run.len() - run.trim_start_matches(['.', '-']).len());
        let host = &w[start..(from + name.len()).max(start)];
        // (not a part of a path, or of something else that isn't one)
        let alone = !w[..start].ends_with(['/', '\\', '_', '@', '=', '&', '#', '$', ':', '~']);
        if alone && whole(host) && ENDS.contains(&last.to_ascii_lowercase().as_str()) && !w[at..].starts_with(['_', '\\', '$', '=']) {
            // with a path, if there is one
            let more = &w[start..];
            let link = if name.len() == run.len() && w[at..].starts_with(['/', ':', '?', '#']) { trimmed(more) } else { host };
            let port = link[host.len()..].strip_prefix(':').is_none_or(|p| p.starts_with(|c: char| c.is_ascii_digit()));
            let link = if port { link } else { host };
            put(start..start + link.len(), format!("http://{link}"));
            at = at.max(start + link.len());
        }
    }
}

/// Where a mail's link leads: to the web, or to a phone number. (Some are written without their
/// "https://", and a mail can say a lot that nobody should be sent to with a click.)
pub fn address(link: &str) -> Option<String> {
    let link: String = link.trim().chars().filter(|c| !c.is_control()).collect();
    let low = link.to_ascii_lowercase();
    if ["https://", "http://"].iter().any(|p| low.starts_with(p) && low.len() > p.len()) {
        return Some(link);
    }
    if let Some(n) = low.strip_prefix("tel:") {
        let n: String = n.chars().filter(|c| c.is_ascii_digit() || "+*#".contains(*c)).collect();
        return (!n.is_empty()).then(|| format!("tel:{n}"));
    }
    if let Some(rest) = link.strip_prefix("//").filter(|r| r.contains('.')) {
        return Some(format!("https://{rest}"));
    }
    let bare = find(&link).first().is_some_and(|(r, to)| r.start == 0 && to.starts_with("http://"));
    bare.then(|| format!("http://{link}"))
}

/// Without the marks after it that aren't a part of it: "(see https://x.com/a_(b))." is about
/// `https://x.com/a_(b)`.
fn trimmed(mut s: &str) -> &str {
    let count = |s: &str, c: char| s.matches(c).count();
    while let Some(c) = s.chars().next_back() {
        let off = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '’' | '‘' | '…' | '|' => true,
            ')' => count(s, ')') > count(s, '('),
            ']' => count(s, ']') > count(s, '['),
            '}' => count(s, '}') > count(s, '{'),
            _ => false,
        };
        if !off {
            break;
        }
        s = &s[..s.len() - c.len_utf8()];
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(s: &str) -> Vec<(String, String)> {
        find(s).into_iter().map(|(r, to)| (s[r].to_string(), to)).collect()
    }

    #[test]
    fn where_links_lead() {
        for (link, to) in [
            ("https://x.com/a?b=c#d", "https://x.com/a?b=c#d"),
            (" HTTP://X.com/ ", "HTTP://X.com/"),
            ("https://x.com/a\n/b", "https://x.com/a/b"),
            ("www.x.com/a", "http://www.x.com/a"),
            ("x.co.il", "http://x.co.il"),
            ("//cdn.x.com/a", "https://cdn.x.com/a"),
            ("tel:+972 (3) 555-1234", "tel:+97235551234"),
            ("https://", ""),
            ("javascript:alert(1)", ""),
            ("file:///C:/Windows/notepad.exe", ""),
            ("C:\\Windows\\notepad.exe", ""),
            ("ms-settings:", ""),
            ("page.html", ""),
            ("#top", ""),
            ("dana@x.com", ""),
            ("tel:", ""),
            ("", ""),
        ] {
            assert_eq!(address(link).unwrap_or_default(), to, "{link:?}");
        }
    }

    fn one(s: &str) -> (String, String) {
        let v = all(s);
        assert_eq!(v.len(), 1, "{s}: {v:?}");
        v.into_iter().next().unwrap()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn web_addresses() {
        assert_eq!(one("see https://example.com/x?a=1&b=2."), pair("https://example.com/x?a=1&b=2", "https://example.com/x?a=1&b=2"));
        assert_eq!(one("www.google.com"), pair("www.google.com", "http://www.google.com"));
        assert_eq!(one("HTTPS://X.COM/A, then"), pair("HTTPS://X.COM/A", "HTTPS://X.COM/A"));
        assert_eq!(one("(https://en.wikipedia.org/wiki/Rust_(language))").0, "https://en.wikipedia.org/wiki/Rust_(language)");
        assert_eq!(one("(see https://x.com/a)").0, "https://x.com/a");
        assert_eq!(one("link:https://x.com/a;").0, "https://x.com/a");
        assert_eq!(one("*https://x.com*").0, "https://x.com");
        assert_eq!(one("<https://x.com/a>").0, "https://x.com/a");
        assert_eq!(one("http://localhost:3000/x").0, "http://localhost:3000/x");
        assert_eq!(one("https://[::1]/a").0, "https://[::1]/a");
        assert_eq!(one("https://x.com/דף/1").0, "https://x.com/דף/1");
        assert_eq!(one("אתר:www.x.co.il").1, "http://www.x.co.il");
        for none in ["https://", "http://.", "www.", "www.a", "awww.x", "xhttp:", "a://b.c"] {
            assert!(all(none).is_empty(), "{none}: {:?}", all(none));
        }
    }

    #[test]
    fn without_a_protocol() {
        assert_eq!(one("our shop example.com has it"), pair("example.com", "http://example.com"));
        assert_eq!(one("example.com/page?x=1."), pair("example.com/page?x=1", "http://example.com/page?x=1"));
        assert_eq!(one("in ב-Example.co.il!"), pair("Example.co.il", "http://Example.co.il"));
        assert_eq!(one("(example.org)").0, "example.org");
        assert_eq!(one("example.com:8080/x").0, "example.com:8080/x");
        assert_eq!(one("example.com: here").0, "example.com");
        assert_eq!(all("a.com,b.net;c.org").len(), 3);
        for none in ["1.2.3", "main.rs", "notes.txt", "e.g. this", "a.m.", "etc...com", "it.was", "src/foo.com", "C:\\dir\\foo.com", "x_foo.com", "-.com", "com", ".com", "a..com", "3.50", "node.js", "foo.com_x"] {
            assert!(all(none).is_empty(), "{none}: {:?}", all(none));
        }
    }

    #[test]
    fn mail_addresses() {
        assert_eq!(one("mail dana@example.com, thanks"), pair("dana@example.com", "mailto:dana@example.com"));
        assert_eq!(one("Dana <dana.l+x@mail.example.co.il> wrote:").0, "dana.l+x@mail.example.co.il");
        assert_eq!(one("ל-info@x.co.il.").0, "info@x.co.il");
        assert_eq!(one("mailto:a@x.com").0, "a@x.com");
        assert_eq!(all("a@x.com,b@x.com;c@x.museum").into_iter().map(|x| x.0).collect::<Vec<_>>(), ["a@x.com", "b@x.com", "c@x.museum"]);
        for none in ["@dana", "a@b", "a@b.", "a.@b.com", "a@.com", "5@3.50", "@x.com"] {
            assert!(all(none).is_empty(), "{none}: {:?}", all(none));
        }
    }
}
