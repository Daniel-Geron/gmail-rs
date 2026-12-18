//! A small, forgiving HTML parser for mail (no browser engine). It builds a plain element tree,
//! keeps `<style>` rules with simple selectors, and leaves scripts out.

#[derive(Debug, Clone)]
pub enum Node {
    Text(String),
    El(El),
}

#[derive(Debug, Clone, Default)]
pub struct El {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

impl El {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class").unwrap_or("").split_whitespace()
    }
    pub fn has_class(&self, c: &str) -> bool {
        self.classes().any(|x| x.eq_ignore_ascii_case(c))
    }
}

const VOID: &[&str] = &["br", "img", "hr", "meta", "link", "input", "col", "area", "base", "wbr", "source", "embed", "param", "track", "basefont", "frame", "keygen"];
const RAW: &[&str] = &["script", "style", "title", "textarea", "xmp", "noscript", "iframe", "object", "svg", "noframes"];
/// Tags whose start closes an open `<p>`.
const CLOSES_P: &[&str] = &["p", "div", "table", "ul", "ol", "dl", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "pre", "hr", "section", "article", "header", "footer", "center", "form", "address", "figure", "nav", "aside", "main"];
/// Tags that are ignored (their children stay).
const TRANSPARENT: &[&str] = &["html", "tbody", "thead", "tfoot", "colgroup", "o:p", "font_", "form", "picture", "head"];

pub struct Doc {
    pub root: El,
    pub css: Vec<Rule>,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub sel: Sel,
    pub decls: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Sel {
    pub tag: Option<String>,
    pub class: Option<String>,
    pub id: Option<String>,
}

impl Sel {
    pub fn matches(&self, el: &El) -> bool {
        if let Some(t) = &self.tag {
            if *t != el.tag {
                return false;
            }
        }
        if let Some(c) = &self.class {
            if !el.has_class(c) {
                return false;
            }
        }
        if let Some(i) = &self.id {
            if el.attr("id") != Some(i.as_str()) {
                return false;
            }
        }
        true
    }
}

pub fn parse(src: &str) -> Doc {
    let mut p = Parser { s: src, i: 0, stack: vec![El { tag: "root".into(), ..Default::default() }], css: String::new(), in_head: false };
    p.run();
    while p.stack.len() > 1 {
        p.pop();
    }
    let root = p.stack.pop().unwrap();
    Doc { root, css: parse_css(&p.css) }
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
    stack: Vec<El>,
    css: String,
    in_head: bool,
}

impl Parser<'_> {
    fn pop(&mut self) {
        if self.stack.len() > 1 {
            let el = self.stack.pop().unwrap();
            self.stack.last_mut().unwrap().kids.push(Node::El(el));
        }
    }

    fn open(&self, tag: &str) -> Option<usize> {
        self.stack.iter().rposition(|e| e.tag == tag)
    }

    /// Closes elements down to (and including) the innermost `tag`, but not past any of `stop`.
    fn close_to(&mut self, tag: &str, stop: &[&str]) {
        if let Some(pos) = self.stack.iter().rposition(|e| e.tag == tag || stop.contains(&e.tag.as_str())) {
            if pos > 0 && self.stack[pos].tag == tag {
                while self.stack.len() > pos {
                    self.pop();
                }
            }
        }
    }

    fn text(&mut self, t: &str) {
        if t.is_empty() || self.in_head {
            return;
        }
        let t = decode_entities(t);
        let top = self.stack.last_mut().unwrap();
        if let Some(Node::Text(prev)) = top.kids.last_mut() {
            prev.push_str(&t);
        } else {
            top.kids.push(Node::Text(t));
        }
    }

    fn run(&mut self) {
        let bytes = self.s.as_bytes();
        while self.i < bytes.len() {
            let rest = &self.s[self.i..];
            let Some(lt) = rest.find('<') else {
                self.text(rest);
                self.i = bytes.len();
                break;
            };
            if lt > 0 {
                self.text(&rest[..lt]);
                self.i += lt;
                continue;
            }
            // at '<'
            if rest.starts_with("<!--") {
                self.i += rest.find("-->").map_or(rest.len(), |e| e + 3);
                continue;
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                self.i += rest.find('>').map_or(rest.len(), |e| e + 1);
                continue;
            }
            let end_tag = rest.starts_with("</");
            let name_start = if end_tag { 2 } else { 1 };
            let name: String = rest[name_start..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-' || *c == '_').collect::<String>().to_ascii_lowercase();
            if name.is_empty() {
                self.text("<");
                self.i += 1;
                continue;
            }
            // find the end of the tag, minding quoted attribute values
            let mut j = name_start + name.len();
            let rb = rest.as_bytes();
            let mut quote: Option<u8> = None;
            while j < rb.len() {
                let c = rb[j];
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b'>' => break,
                    None => {}
                }
                j += 1;
            }
            let inner = &rest[name_start + name.len()..j.min(rest.len())];
            self.i += (j + 1).min(rest.len());
            if end_tag {
                self.end(&name);
                continue;
            }
            let self_closing = inner.trim_end().ends_with('/');
            let attrs = parse_attrs(inner);
            if RAW.contains(&name.as_str()) {
                let close = format!("</{name}");
                let body_end = find_ci(&self.s[self.i..], &close).map_or(self.s.len(), |e| self.i + e);
                let body = &self.s[self.i..body_end];
                if name == "style" {
                    self.css.push_str(body);
                    self.css.push('\n');
                }
                if name == "textarea" {
                    self.start("div", attrs.clone());
                    self.text(body);
                    self.end("div");
                }
                self.i = self.s[body_end..].find('>').map_or(self.s.len(), |e| body_end + e + 1);
                continue;
            }
            if self_closing && !VOID.contains(&name.as_str()) {
                self.start(&name, attrs);
                self.end(&name);
                continue;
            }
            self.start(&name, attrs);
        }
    }

    fn start(&mut self, name: &str, attrs: Vec<(String, String)>) {
        match name {
            "head" => {
                self.in_head = true;
                return;
            }
            "body" => {
                self.in_head = false;
                // keep its colors as a wrapper
                let el = El { tag: "div".into(), attrs, kids: vec![] };
                self.stack.push(el);
                self.stack.last_mut().unwrap().attrs.push(("data-body".into(), "1".into()));
                return;
            }
            "meta" | "link" | "base" => return,
            _ => {}
        }
        if TRANSPARENT.contains(&name) {
            return;
        }
        if self.in_head {
            // content outside <body> in broken mail
            self.in_head = false;
        }
        if CLOSES_P.contains(&name) && self.stack.last().is_some_and(|e| e.tag == "p") {
            self.pop();
        }
        match name {
            "li" => self.close_to("li", &["ul", "ol", "table"]),
            "dt" | "dd" => {
                self.close_to("dt", &["dl"]);
                self.close_to("dd", &["dl"]);
            }
            "tr" => {
                self.close_to("td", &["table", "tr"]);
                self.close_to("th", &["table", "tr"]);
                self.close_to("tr", &["table"]);
            }
            "td" | "th" => {
                self.close_to("td", &["table", "tr"]);
                self.close_to("th", &["table", "tr"]);
                // a cell straight inside a table: give it a row
                if self.stack.last().is_some_and(|e| e.tag == "table") {
                    self.stack.push(El { tag: "tr".into(), ..Default::default() });
                }
            }
            "option" => self.close_to("option", &["select"]),
            _ => {}
        }
        let el = El { tag: name.to_string(), attrs, kids: vec![] };
        if VOID.contains(&name) {
            self.stack.last_mut().unwrap().kids.push(Node::El(el));
        } else {
            self.stack.push(el);
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "head" => {
                self.in_head = false;
                return;
            }
            "body" => {
                if let Some(pos) = self.stack.iter().rposition(|e| e.attr("data-body").is_some()) {
                    while self.stack.len() > pos {
                        self.pop();
                    }
                }
                return;
            }
            "br" => {
                self.start("br", vec![]);
                return;
            }
            "p" if self.open("p").is_none() => {
                self.start("p", vec![]);
                self.pop();
                return;
            }
            _ => {}
        }
        if TRANSPARENT.contains(&name) {
            return;
        }
        // tables close everything opened inside them
        let stop: &[&str] = match name {
            "td" | "th" | "tr" => &["table"],
            "li" => &["ul", "ol"],
            _ => &[],
        };
        if let Some(pos) = self.stack.iter().rposition(|e| e.tag == name || stop.contains(&e.tag.as_str())) {
            if pos > 0 && self.stack[pos].tag == name {
                while self.stack.len() > pos {
                    self.pop();
                }
            }
        }
    }
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' && b[i] != b'>' {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = s[vs..i.min(s.len())].to_string();
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = s[vs..i].to_string();
            }
        }
        out.push((name, decode_entities(&value)));
    }
    out
}

// ------------------------------------------------------------------ entities

fn named(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "hellip" => "…",
        "mdash" => "—",
        "ndash" => "–",
        "lsquo" => "‘",
        "rsquo" => "’",
        "sbquo" => "‚",
        "ldquo" => "“",
        "rdquo" => "”",
        "bdquo" => "„",
        "bull" => "•",
        "middot" => "·",
        "laquo" => "«",
        "raquo" => "»",
        "lsaquo" => "‹",
        "rsaquo" => "›",
        "zwnj" => "\u{200c}",
        "zwj" => "\u{200d}",
        "lrm" => "\u{200e}",
        "rlm" => "\u{200f}",
        "shy" => "\u{ad}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "euro" => "€",
        "pound" => "£",
        "yen" => "¥",
        "cent" => "¢",
        "times" => "×",
        "divide" => "÷",
        "deg" => "°",
        "plusmn" => "±",
        "sect" => "§",
        "para" => "¶",
        "iexcl" => "¡",
        "iquest" => "¿",
        "larr" => "←",
        "rarr" => "→",
        "uarr" => "↑",
        "darr" => "↓",
        "hearts" => "♥",
        "check" => "✓",
        "star" => "☆",
        "frac12" => "½",
        "frac14" => "¼",
        "frac34" => "¾",
        "sup2" => "²",
        "micro" => "µ",
        "agrave" => "à",
        "aacute" => "á",
        "acirc" => "â",
        "atilde" => "ã",
        "auml" => "ä",
        "aring" => "å",
        "aelig" => "æ",
        "ccedil" => "ç",
        "egrave" => "è",
        "eacute" => "é",
        "ecirc" => "ê",
        "euml" => "ë",
        "igrave" => "ì",
        "iacute" => "í",
        "icirc" => "î",
        "iuml" => "ï",
        "ntilde" => "ñ",
        "ograve" => "ò",
        "oacute" => "ó",
        "ocirc" => "ô",
        "otilde" => "õ",
        "ouml" => "ö",
        "oslash" => "ø",
        "ugrave" => "ù",
        "uacute" => "ú",
        "ucirc" => "û",
        "uuml" => "ü",
        "yacute" => "ý",
        "szlig" => "ß",
        "Agrave" => "À",
        "Aacute" => "Á",
        "Auml" => "Ä",
        "Ccedil" => "Ç",
        "Eacute" => "É",
        "Ntilde" => "Ñ",
        "Ouml" => "Ö",
        "Uuml" => "Ü",
        _ => return None,
    })
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        let after = &rest[p + 1..];
        let end = after.char_indices().take(12).find(|(_, c)| *c == ';' || c.is_whitespace() || *c == '&' || *c == '<').map(|(i, c)| (i, c == ';'));
        let (len, semi) = end.unwrap_or((after.len().min(12), false));
        let name = &after[..len];
        let mut done = false;
        if let Some(num) = name.strip_prefix('#') {
            let v = if let Some(h) = num.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok() } else { num.parse::<u32>().ok() };
            if let Some(c) = v.and_then(|v| char::from_u32(if v == 0 { 0xfffd } else { v })) {
                out.push(c);
                done = true;
            }
        } else if let Some(t) = named(name) {
            out.push_str(t);
            done = true;
        } else if !semi {
            // "&nbsp" without the semicolon, followed by text
            for k in (2..=name.len().min(6)).rev() {
                if let Some(t) = name.get(..k).and_then(named) {
                    out.push_str(t);
                    out.push_str(&name[k..]);
                    done = true;
                    break;
                }
            }
        }
        if done {
            rest = &after[(len + usize::from(semi)).min(after.len())..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// ------------------------------------------------------------------ CSS

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("/*") {
        out.push_str(&rest[..p]);
        rest = rest[p..].find("*/").map_or("", |e| &rest[p + e + 2..]);
    }
    out.push_str(rest);
    out.replace("<!--", "").replace("-->", "")
}

/// Rules with simple selectors (`.x`, `p`, `td.x`, `#y`) from the mail's `<style>` blocks.
/// @media blocks (mostly phone layouts) and complex selectors are skipped.
pub fn parse_css(src: &str) -> Vec<Rule> {
    let s = strip_comments(src);
    let mut rules = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let Some(open) = s[i..].find('{').map(|p| i + p) else { break };
        let head = s[i..open].trim();
        // find the matching brace
        let mut depth = 0;
        let mut j = open;
        while j < b.len() {
            match b[j] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let body = &s[open + 1..j.min(s.len())];
        i = j + 1;
        if head.starts_with('@') {
            continue;
        }
        let decls = parse_decls(body);
        if decls.is_empty() {
            continue;
        }
        for sel in head.split(',') {
            let sel = sel.trim();
            if sel.is_empty() || sel.contains([' ', '>', '+', '~', ':', '[', '*']) {
                continue;
            }
            if let Some(sel) = parse_sel(sel) {
                rules.push(Rule { sel, decls: decls.clone() });
            }
        }
    }
    rules
}

fn parse_sel(s: &str) -> Option<Sel> {
    let mut sel = Sel { tag: None, class: None, id: None };
    let mut cur = String::new();
    let mut kind = 't';
    let flush = |kind: char, cur: &mut String, sel: &mut Sel| {
        if cur.is_empty() {
            return;
        }
        let v = std::mem::take(cur);
        match kind {
            't' => sel.tag = Some(v.to_ascii_lowercase()),
            '.' => sel.class = Some(v),
            _ => sel.id = Some(v),
        }
    };
    for c in s.chars() {
        if c == '.' || c == '#' {
            flush(kind, &mut cur, &mut sel);
            kind = c;
        } else {
            cur.push(c);
        }
    }
    flush(kind, &mut cur, &mut sel);
    (sel.tag.is_some() || sel.class.is_some() || sel.id.is_some()).then_some(sel)
}

pub fn parse_decls(s: &str) -> Vec<(String, String)> {
    s.split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            let v = v.trim().trim_end_matches("!important").trim();
            Some((k.trim().to_ascii_lowercase(), v.to_string()))
        })
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(n: &Node) -> String {
        match n {
            Node::Text(t) => t.clone(),
            Node::El(e) => e.kids.iter().map(text).collect(),
        }
    }
    #[test]
    fn basic() {
        let d = parse("<html><head><style>.x{display:none}</style></head><body><p>Hi &amp; <b>bye</b><p>two</body>");
        assert_eq!(d.css.len(), 1);
        let t: String = d.root.kids.iter().map(text).collect();
        assert_eq!(t, "Hi & byetwo");
    }
    #[test]
    fn tables() {
        let d = parse("<table><tr><td>a<td>b</table>");
        let Node::El(t) = &d.root.kids[0] else { panic!() };
        assert_eq!(t.tag, "table");
        let Node::El(tr) = &t.kids[0] else { panic!() };
        assert_eq!(tr.kids.len(), 2);
    }
}
