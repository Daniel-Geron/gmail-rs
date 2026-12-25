//! Mail formats: Gmail's message JSON (headers + MIME part tree) in, RFC 5322 messages out.

use crate::model::{Address, Attachment, Message, MsgMeta, ThreadSummary};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

pub fn b64url_decode(s: &str) -> Vec<u8> {
    let s = s.trim_end_matches('=');
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.as_bytes())
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(s.replace(['-'], "+").replace('_', "/").as_bytes()))
        .unwrap_or_default()
}

pub fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Bytes in a named character set (from a Content-Type) to text.
pub fn decode_charset(bytes: &[u8], charset: &str) -> String {
    let cs = charset.trim().trim_matches('"').to_ascii_lowercase();
    if cs.is_empty() || cs == "utf-8" || cs == "utf8" || cs == "us-ascii" {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    // Gmail's API hands some bodies over as UTF-8 while the headers still name the old character
    // set (and some senders mislabel their mail): text that is valid UTF-8 with non-ASCII
    // letters in it practically never is anything else
    if !bytes.is_ascii() {
        if let Ok(t) = std::str::from_utf8(bytes) {
            return t.to_string();
        }
    }
    match encoding_rs::Encoding::for_label(cs.as_bytes()) {
        Some(enc) => enc.decode(bytes).0.into_owned(),
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// RFC 2047 encoded words in headers (`=?utf-8?B?...?=`), in case Gmail left any in.
pub fn decode_words(s: &str) -> String {
    if !s.contains("=?") {
        return s.to_string();
    }
    let mut out = String::new();
    // words in a row in the same character set are decoded together: some programs cut a letter
    // in two between them
    let mut held: Option<(String, Vec<u8>)> = None;
    fn done(out: &mut String, held: &mut Option<(String, Vec<u8>)>) {
        if let Some((cs, bytes)) = held.take() {
            out.push_str(&decode_charset(&bytes, &cs));
        }
    }
    let mut rest = s;
    while let Some(start) = rest.find("=?") {
        let before = &rest[..start];
        if held.is_none() || !before.trim().is_empty() {
            done(&mut out, &mut held);
            out.push_str(before);
        }
        let parts: Vec<&str> = rest[start + 2..].splitn(3, '?').collect();
        let word = match parts[..] {
            [cs, enc, tail] if !cs.contains(' ') && enc.len() == 1 => tail.find("?=").map(|end| (cs, enc, &tail[..end], &tail[end + 2..])),
            _ => None,
        };
        let Some((cs, enc, text, after)) = word else {
            done(&mut out, &mut held);
            out.push_str("=?");
            rest = &rest[start + 2..];
            continue;
        };
        let bytes = if enc.eq_ignore_ascii_case("b") {
            base64::engine::general_purpose::STANDARD_NO_PAD.decode(text.trim_end_matches('=')).unwrap_or_default()
        } else {
            qp_decode(&text.replace('_', " "), false)
        };
        let cs = cs.split('*').next().unwrap_or(cs).to_ascii_lowercase();
        match &mut held {
            Some((c, b)) if *c == cs => b.extend(bytes),
            _ => {
                done(&mut out, &mut held);
                held = Some((cs, bytes));
            }
        }
        rest = after;
    }
    done(&mut out, &mut held);
    out.push_str(rest);
    out
}

pub fn qp_decode(s: &str, soft_breaks: bool) -> Vec<u8> {
    qp_bytes(s.as_bytes(), soft_breaks)
}

/// Quoted-printable: "=D7=A9", and lines that go on after a "=" at their end.
pub fn qp_bytes(b: &[u8], soft_breaks: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            if soft_breaks {
                // (some programs leave spaces behind it)
                let end = i + 1 + b[i + 1..].iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
                let n = match b[end..] {
                    [b'\r', b'\n', ..] => 2,
                    [b'\r' | b'\n', ..] => 1,
                    // (the very end)
                    [] => 0,
                    _ => usize::MAX,
                };
                if n != usize::MAX {
                    i = end + n;
                    continue;
                }
            }
            if let Some(v) = hex_byte(&b[i + 1..]) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The byte two hexadecimal digits stand for.
fn hex_byte(b: &[u8]) -> Option<u8> {
    let digit = |i: usize| (*b.get(i)? as char).to_digit(16);
    Some((digit(0)? * 16 + digit(1)?) as u8)
}

/// HTML entities in Gmail's snippets ("&#39;", "&amp;").
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    crate::html::decode_entities(s)
}

/// Marks that can't be seen: what comes along when an address is copied from a page or from
/// Hebrew text, and makes Gmail refuse it.
fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}') || c.is_control() && c != '\n' && c != '\t'
}

/// Where the quotes that open at `i` close: the next one that has what comes after a name
/// behind it. A quotation mark inside a name (עו"ד) isn't one. None: they aren't quotes at all.
fn closing_quote(c: &[char], i: usize) -> Option<usize> {
    let mut k = i + 1;
    while k < c.len() {
        match c[k] {
            '\\' => k += 1,
            '"' if c[k + 1..].iter().find(|x| !x.is_whitespace()).is_none_or(|x| "<,;@(\"".contains(*x)) => return Some(k),
            _ => {}
        }
        k += 1;
    }
    None
}

/// Cuts an address list at its commas (semicolons, line ends), but not at those inside quotes,
/// brackets and parentheses.
fn split_list(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut cur, mut i) = (vec![], String::new(), 0);
    while i < c.len() {
        let to = match c[i] {
            '"' if cur.trim().is_empty() => closing_quote(&c, i),
            '<' => c[i..].iter().position(|x| "<>\n".contains(*x) && *x != '<').filter(|n| c[i + n] == '>').map(|n| i + n),
            '(' => c[i..].iter().position(|x| ")<\n".contains(*x)).filter(|n| c[i + n] == ')').map(|n| i + n),
            ',' | ';' | '\n' => {
                out.push(std::mem::take(&mut cur));
                i += 1;
                continue;
            }
            _ => None,
        };
        let to = to.unwrap_or(i);
        cur.extend(&c[i..=to]);
        i = to + 1;
    }
    out.push(cur);
    out
}

/// Splits an address list ("Dana <d@x.com>, \"Levi, Ron\" <r@y.com>") into addresses. What
/// isn't an address is kept as one that isn't [`Address::valid`], so that nothing typed gets
/// lost without a word.
pub fn parse_addresses(s: &str) -> Vec<Address> {
    let mut out: Vec<Address> = vec![];
    // pieces without an address: the start of a name with commas in it, if one follows
    let mut held: Vec<String> = vec![];
    for part in split_list(s) {
        let part = part.trim();
        if part.trim_matches(|c: char| invisible(c) || c.is_whitespace()).is_empty() {
            continue;
        }
        // "Friends: a@x.com, b@y.com;" and "undisclosed-recipients:;"
        let part = match part.split_once(':') {
            Some((group, rest)) if !group.contains(['@', '<', '"', '=']) && !group.trim().eq_ignore_ascii_case("mailto") => rest.trim(),
            _ => part,
        };
        if part.is_empty() {
            held.clear();
            continue;
        }
        if !part.contains('@') && !part.contains('<') {
            held.push(part.to_string());
            continue;
        }
        let whole = match part.find('<') {
            // Levi, Ron <r@y.com>
            Some(p) if !held.is_empty() && !part[..p].trim().is_empty() => format!("{}, {part}", std::mem::take(&mut held).join(", ")),
            _ => part.to_string(),
        };
        out.extend(held.drain(..).filter_map(|h| parse_address(&h)));
        out.extend(parse_address(&whole));
    }
    out.extend(held.drain(..).filter_map(|h| parse_address(&h)));
    out
}

/// One address: `Dana <d@x.com>`, `d@x.com`, `<d@x.com>`, `d@x.com (Dana)`.
pub fn parse_address(p: &str) -> Option<Address> {
    let p: String = p.chars().filter(|c| !invisible(*c)).map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let p = p.trim();
    if p.is_empty() {
        return None;
    }
    let (name, email) = match (p.rfind('<'), p.rfind('>')) {
        (Some(a), Some(b)) if a < b => (p[..a].to_string(), &p[a + 1..b]),
        // "Dana <d@x.com" (cut off while copying)
        (Some(a), None) if p[a..].contains('@') => (p[..a].to_string(), &p[a + 1..]),
        _ => match p.strip_suffix(')').and_then(|x| x.split_once('(')) {
            Some((mail, name)) if mail.trim().contains('@') && !mail.trim().contains(' ') => (name.to_string(), mail),
            _ => (String::new(), p.trim_matches(['<', '>', '\''])),
        },
    };
    let email = email.trim();
    let email = if email.get(..7).is_some_and(|m| m.eq_ignore_ascii_case("mailto:")) { &email[7..] } else { email };
    let email = if email.contains('@') { email.trim_end_matches('.') } else { email };
    Some(Address { name: clean_name(&name), email: email.to_string() })
}

/// A name without the quotes around it and what a header needs to carry it.
fn clean_name(s: &str) -> String {
    let mut s = s.trim();
    // Outlook likes 'dana@x.com'
    for q in ['"', '\''] {
        if s.len() > 1 && s.starts_with(q) && s.ends_with(q) {
            s = s[1..s.len() - 1].trim();
        }
    }
    let mut t = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek()) {
            ('\\', Some('"' | '\\' | '\'')) => t.extend(it.next()),
            _ => t.push(c),
        }
    }
    decode_words(&t).chars().filter(|c| !invisible(*c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Addresses as people type and paste them: also with only spaces between them.
pub fn typed_addresses(s: &str) -> Vec<Address> {
    let loose = !s.contains(['<', '"', '(']) && s.split([',', ';', '\n']).any(|p| p.split_whitespace().filter(|w| w.contains('@')).count() > 1);
    if loose { parse_addresses(&s.split_whitespace().collect::<Vec<_>>().join(",")) } else { parse_addresses(s) }
}

fn headers(payload: &Value) -> Vec<(String, String)> {
    payload
        .get("headers")
        .and_then(|h| h.as_array())
        .map(|a| a.iter().filter_map(|h| Some((h.get("name")?.as_str()?.to_string(), h.get("value")?.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

fn header<'a>(h: &'a [(String, String)], name: &str) -> &'a str {
    h.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).unwrap_or("")
}

/// The parameters of a header's value, cut at the semicolons that aren't in quotes.
fn params(value: &str) -> Vec<(String, String)> {
    let (mut pieces, mut cur, mut quoted) = (vec![], String::new(), false);
    let mut it = value.chars();
    while let Some(c) = it.next() {
        match c {
            ';' if !quoted => {
                pieces.push(std::mem::take(&mut cur));
                continue;
            }
            '\\' if quoted => {
                cur.push(c);
                cur.extend(it.next());
                continue;
            }
            '"' => quoted = !quoted,
            _ => {}
        }
        cur.push(c);
    }
    pieces.push(cur);
    let clean = |p: &String| {
        let (k, v) = p.split_once('=')?;
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        let Some(q) = v.strip_prefix('"') else {
            // (these are one word; what's behind it is a remark)
            let one = matches!(k.as_str(), "charset" | "boundary");
            return Some((k, if one { v.split_whitespace().next().unwrap_or("").to_string() } else { v.to_string() }));
        };
        let mut out = String::new();
        let mut it = q.chars().peekable();
        while let Some(c) = it.next() {
            match (c, it.peek()) {
                ('\\', Some('"' | '\\')) => out.extend(it.next()),
                ('"', _) => break,
                _ => out.push(c),
            }
        }
        Some((k, out))
    };
    pieces.iter().skip(1).filter_map(clean).collect()
}

/// A parameter of a header's value (`charset` in `text/html; charset="utf-8"`).
pub fn param(value: &str, name: &str) -> String {
    let all = params(value);
    let name = name.to_ascii_lowercase();
    let get = |k: String| all.iter().find(|p| p.0 == k).map(|p| p.1.as_str());
    // RFC 2231: name*=utf-8''name%20here, and in pieces: name*0*=utf-8''name%20; name*1=here
    let (mut charset, mut bytes, mut any) = (String::new(), vec![], false);
    let mut more = |v: &str, coded: bool, first: bool| {
        any = true;
        if !coded {
            bytes.extend(v.as_bytes());
            return;
        }
        let v = match v.splitn(3, '\'').collect::<Vec<_>>()[..] {
            [cs, _, rest] if first => {
                charset = cs.to_string();
                rest
            }
            _ => v,
        };
        bytes.extend(percent_decode(v));
    };
    if let Some(v) = get(format!("{name}*")) {
        more(v, true, true);
    } else {
        for n in 0.. {
            match (get(format!("{name}*{n}*")), get(format!("{name}*{n}"))) {
                (Some(v), _) => more(v, true, n == 0),
                (_, Some(v)) => more(v, false, n == 0),
                _ => break,
            }
        }
    }
    let plain = if any { decode_charset(&bytes, &charset) } else { get(name).unwrap_or("").to_string() };
    decode_words(&plain)
}

pub fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if let (b'%', Some(v)) = (b[i], hex_byte(&b[i + 1..])) {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn labels_of(v: &Value) -> Vec<String> {
    v.get("labelIds").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn date_of(v: &Value) -> i64 {
    v.get("internalDate").and_then(|d| d.as_str().and_then(|s| s.parse().ok()).or_else(|| d.as_i64())).unwrap_or(0)
}

/// One message of a `format=metadata` answer.
pub fn meta(v: &Value) -> MsgMeta {
    let h = headers(v.get("payload").unwrap_or(&Value::Null));
    let from = parse_address(header(&h, "From")).unwrap_or_default();
    MsgMeta {
        id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        from_name: from.name,
        from_email: from.email,
        to: header(&h, "To").to_string(),
        date: date_of(v),
        labels: labels_of(v),
        file: {
            let ct = header(&h, "Content-Type").to_ascii_lowercase();
            ct.starts_with("multipart/mixed") || ct.starts_with("application/") || ct.starts_with("text/calendar") || v.pointer("/payload/mimeType").is_some_and(|t| t == "multipart/mixed")
        },
        snippet: unescape(v.get("snippet").and_then(|s| s.as_str()).unwrap_or("")),
    }
}

/// A conversation from `threads.get?format=metadata`.
pub fn summary(v: &Value) -> Option<ThreadSummary> {
    // (or its only message)
    let alone = std::slice::from_ref(v);
    let (id, msgs) = match (v.get("messages"), v.get("threadId")) {
        (Some(m), _) => (v.get("id")?, m.as_array()?.as_slice()),
        (None, Some(t)) => (t, alone),
        _ => return None,
    };
    let id = id.as_str()?.to_string();
    let subject = msgs.iter().map(|m| decode_words(header(&headers(m.get("payload").unwrap_or(&Value::Null)), "Subject"))).find(|s| !s.is_empty()).unwrap_or_default();
    let messages: Vec<MsgMeta> = msgs.iter().map(meta).collect();
    Some(ThreadSummary {
        id,
        history_id: v.get("historyId").and_then(|h| h.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0),
        snippet: messages.iter().rev().map(|m| m.snippet.clone()).find(|s| !s.is_empty()).unwrap_or_default(),
        subject,
        attachment: messages.iter().any(|m| m.file),
        messages,
    })
}

/// Whose signature it has. Only what Gmail itself wrote about it counts (its header is the first
/// one; the sender can write any others).
fn signed_by(h: &[(String, String)], from: &str) -> String {
    let Some((_, v)) = h.iter().find(|(n, _)| n.eq_ignore_ascii_case("Authentication-Results")) else { return String::new() };
    if !v.trim_start().starts_with("mx.google.com") {
        return String::new();
    }
    let good = v.split(';').map(str::trim).filter(|p| p.starts_with("dkim=pass"));
    let who: Vec<&str> = good.filter_map(|p| p.split_whitespace().find_map(|w| w.strip_prefix("header.i=").or(w.strip_prefix("header.d=")))).map(|w| w.rsplit('@').next().unwrap_or(w)).collect();
    // the sender's own rather than that of a service that sent it
    let dom = from.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    let own = |w: &&&str| dom == w.to_ascii_lowercase() || dom.ends_with(&format!(".{}", w.to_ascii_lowercase()));
    who.iter().find(own).or(who.first()).map(|w| w.to_string()).unwrap_or_default()
}

/// What Gmail found out about where it's from (SPF, DKIM, DMARC), from its own header as above:
/// ("SPF", "PASS with IP 1.2.3.4").
pub fn checks(results: &str) -> Vec<(&'static str, String)> {
    if !results.trim_start().starts_with("mx.google.com") {
        return vec![];
    }
    let parts: Vec<&str> = results.split(';').map(str::trim).collect();
    let of = |what: &str| parts.iter().copied().filter(|p| p.starts_with(what)).collect::<Vec<&str>>();
    let how = |p: &str| p.split(['=', ' ', '(']).nth(1).unwrap_or("").to_ascii_uppercase();
    let mut out = vec![];
    if let Some(p) = of("spf=").first() {
        let ip = p.split_whitespace().find(|w| w.parse::<std::net::IpAddr>().is_ok());
        out.push(("SPF", how(p) + &ip.map(|i| format!(" with IP {i}")).unwrap_or_default()));
    }
    let signed = of("dkim=");
    if let Some(p) = signed.iter().find(|p| p.starts_with("dkim=pass")).or(signed.first()) {
        let who = p.split_whitespace().find_map(|w| w.strip_prefix("header.i=").or(w.strip_prefix("header.d="))).map(|w| w.rsplit('@').next().unwrap_or(w));
        out.push(("DKIM", format!("'{}'", how(p)) + &who.map(|w| format!(" with domain {w}")).unwrap_or_default()));
    }
    if let Some(p) = of("dmarc=").first() {
        out.push(("DMARC", format!("'{}'", how(p))));
    }
    out
}

/// Whether it came to Gmail encrypted, from the line Gmail wrote when it got it.
fn encrypted(h: &[(String, String)]) -> Option<bool> {
    let got = h.iter().find(|(n, v)| n.eq_ignore_ascii_case("Received") && v.contains("by mx.google.com"))?;
    Some(got.1.contains("SMTPS ") || got.1.contains("version=TLS"))
}

/// A full message (`format=full`): headers, the best text and HTML bodies, and attachments.
pub fn message(v: &Value) -> Message {
    let payload = v.get("payload").cloned().unwrap_or(Value::Null);
    let h = headers(&payload);
    let mut m = Message {
        id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        thread_id: v.get("threadId").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        labels: labels_of(v),
        from: parse_address(header(&h, "From")).unwrap_or_default(),
        to: parse_addresses(header(&h, "To")),
        cc: parse_addresses(header(&h, "Cc")),
        bcc: parse_addresses(header(&h, "Bcc")),
        reply_to: parse_addresses(header(&h, "Reply-To")),
        subject: decode_words(header(&h, "Subject")),
        date: date_of(v),
        snippet: unescape(v.get("snippet").and_then(|s| s.as_str()).unwrap_or("")),
        message_id: header(&h, "Message-ID").trim().to_string(),
        references: header(&h, "References").trim().to_string(),
        in_reply_to: header(&h, "In-Reply-To").trim().to_string(),
        ..Default::default()
    };
    if m.message_id.is_empty() {
        m.message_id = header(&h, "Message-Id").trim().to_string();
    }
    let unsub = header(&h, "List-Unsubscribe");
    if !unsub.is_empty() {
        // prefer the web link, else mailto
        let links: Vec<&str> = unsub.split(',').map(|s| s.trim().trim_start_matches('<').trim_end_matches('>')).collect();
        m.unsubscribe = links.iter().find(|l| l.starts_with("http")).or(links.first()).map(|s| s.to_string());
        m.unsub_mailto = links.iter().find(|l| l.to_ascii_lowercase().starts_with("mailto:")).map(|s| s.to_string());
        // (the stand-in for Gmail in the tests has no certificate)
        m.one_click = links.iter().any(|l| l.starts_with("https://") || cfg!(test) && l.starts_with("http://127.0.0.1")) && header(&h, "List-Unsubscribe-Post").to_ascii_lowercase().contains("one-click");
    }
    let ret = header(&h, "Return-Path");
    if let Some(dom) = ret.trim_matches(|c| c == '<' || c == '>').split('@').nth(1) {
        m.mailed_by = dom.to_string();
    }
    m.signed_by = signed_by(&h, &m.from.email);
    m.encrypted = encrypted(&h);
    walk(&payload, &mut m, false);
    m
}

/// What a mail is called as a file: by its subject, as Gmail does.
pub fn eml_name(subject: &str) -> String {
    let s: String = subject.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(120).collect();
    let s = s.trim().trim_end_matches('.').trim_end();
    format!("{}.eml", if s.is_empty() { "noname" } else { s })
}

/// A text file's text. Most don't say what character set they're in.
pub fn text_of(b: &[u8], charset: &str) -> String {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(b) {
        return enc.decode(b).0.into_owned();
    }
    if let Ok(t) = std::str::from_utf8(b) {
        return t.to_string();
    }
    if !charset.is_empty() && !charset.eq_ignore_ascii_case("utf-8") && !charset.eq_ignore_ascii_case("us-ascii") {
        return decode_charset(b, charset);
    }
    // letters of the upper half next to each other are words of another alphabet; accents
    // stand alone
    let hebrew = |c: &u8| (0xe0..=0xfa).contains(c);
    let (all, pairs) = (b.iter().filter(|c| hebrew(c)).count(), b.windows(2).filter(|w| hebrew(&w[0]) && hebrew(&w[1])).count());
    decode_charset(b, if pairs * 2 > all { "windows-1255" } else { "windows-1252" })
}

/// The text of a calendar file.
pub fn calendar(b: &[u8], charset: &str) -> String {
    decode_charset(&crate::ics::unfold(b), charset)
}

fn walk(part: &Value, m: &mut Message, in_alternative: bool) {
    let mime = part.get("mimeType").and_then(|x| x.as_str()).unwrap_or("").to_ascii_lowercase();
    let h = headers(part);
    let filename = part.get("filename").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let body = part.get("body").cloned().unwrap_or(Value::Null);
    let unnamed = filename.is_empty() && !header(&h, "Content-Disposition").to_ascii_lowercase().starts_with("attachment");
    // what a mail server tells other machines about a mail that didn't arrive
    if unnamed && matches!(mime.as_str(), "message/delivery-status" | "message/disposition-notification" | "message/feedback-report" | "text/rfc822-headers") {
        return;
    }
    if let Some(parts) = part.get("parts").and_then(|p| p.as_array()) {
        // a mail attached to this one is a file: neither its text nor its files are this one's
        if let ("message/rfc822", Some(id)) = (mime.as_str(), body.get("attachmentId").and_then(|x| x.as_str())) {
            let name = if filename.is_empty() {
                eml_name(&decode_words(header(&parts.first().map(headers).unwrap_or_default(), "Subject")))
            } else {
                decode_words(&filename)
            };
            m.attachments.push(Attachment { id: id.into(), filename: name, mime, size: body.get("size").and_then(|x| x.as_u64()).unwrap_or(0), ..Default::default() });
            return;
        }
        let alt = mime == "multipart/alternative";
        for p in parts {
            walk(p, m, alt || in_alternative);
        }
        return;
    }
    let disposition = header(&h, "Content-Disposition").to_ascii_lowercase();
    let content_id = {
        let c = header(&h, "Content-ID");
        let c = if c.is_empty() { header(&h, "X-Attachment-Id") } else { c };
        (!c.is_empty()).then(|| c.trim().trim_matches(|c| c == '<' || c == '>').to_string())
    };
    let att_id = body.get("attachmentId").and_then(|x| x.as_str()).unwrap_or("").to_string();
    // an emoji reaction: {"version": 1, "emoji": "👍"} (anything else makes it an ordinary mail)
    if mime == "text/vnd.google.email-reaction+json" && !disposition.starts_with("attachment") {
        let data = b64url_decode(body.get("data").and_then(|x| x.as_str()).unwrap_or(""));
        let v: Value = serde_json::from_slice(&data).unwrap_or(Value::Null);
        if v.get("version").and_then(|x| x.as_i64()) == Some(1) {
            if let Some(e) = v.get("emoji").and_then(|x| x.as_str()).filter(|e| !e.trim().is_empty() && e.chars().count() <= 12) {
                m.reaction = Some(e.trim().to_string());
            }
        }
        return;
    }
    let is_text_body = (mime == "text/plain" || mime == "text/html") && filename.is_empty() && !disposition.starts_with("attachment");
    if is_text_body {
        let data = body.get("data").and_then(|x| x.as_str()).unwrap_or("");
        let charset = param(header(&h, "Content-Type"), "charset");
        let text = decode_charset(&b64url_decode(data), &charset);
        if mime == "text/html" {
            match &mut m.html {
                // several HTML parts (mixed with pictures): join them
                Some(prev) if !in_alternative => prev.push_str(&text),
                _ => m.html = Some(text),
            }
        } else {
            match &mut m.text {
                Some(prev) if !in_alternative => {
                    prev.push('\n');
                    prev.push_str(&text)
                }
                _ => m.text = Some(text),
            }
        }
        return;
    }
    if mime.starts_with("multipart/") {
        return;
    }
    let size = body.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
    let inline_data = body.get("data").and_then(|x| x.as_str()).map(b64url_decode);
    let name = if filename.is_empty() {
        let n = param(header(&h, "Content-Type"), "name");
        match mime.as_str() {
            _ if !n.is_empty() => n,
            "text/calendar" | "application/ics" => "invite.ics".into(),
            _ => format!("attachment.{}", mime.split('/').nth(1).unwrap_or("bin")),
        }
    } else {
        decode_words(&filename)
    };
    let inline = content_id.is_some() && !disposition.starts_with("attachment") && mime.starts_with("image/");
    let a = Attachment { id: att_id, filename: name, mime, size, content_id, inline, data: inline_data, charset: param(header(&h, "Content-Type"), "charset") };
    if a.is_calendar() {
        if let (None, Some(d)) = (&m.calendar, &a.data) {
            m.calendar = Some(calendar(d, &a.charset));
        }
        // the same event comes as a part of the text and as a file: Gmail shows it once
        if m.attachments.iter().any(|b| b.is_calendar() && b.filename == a.filename && b.size == a.size) {
            return;
        }
    }
    m.attachments.push(a);
}

// ------------------------------------------------------------------ outgoing

/// A file that goes with a message being written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub mime: String,
    /// (on disk in a file of its own, see keep.rs)
    #[serde(skip)]
    pub data: Arc<Vec<u8>>,
    /// a picture in the text or in the mail quoted under it, by its Content-ID; empty: a file
    /// in the list of attachments
    #[serde(default)]
    pub cid: String,
    /// tells apart files with the same name
    pub id: u64,
    /// still to be downloaded from there: (message, attachment id)
    #[serde(default)]
    pub from: Option<(String, String)>,
    #[serde(default)]
    pub size: u64,
    /// the message being answered or forwarded that it came along with
    #[serde(default)]
    pub of: String,
}

impl Part {
    pub fn new(name: &str, mime: &str, data: Vec<u8>) -> Part {
        Part { name: name.into(), mime: mime.into(), size: data.len() as u64, data: Arc::new(data), id: random(), ..Default::default() }
    }

    /// An attachment of a message in Gmail: fetched if its bytes aren't here yet.
    pub fn of(msg: &str, a: &Attachment) -> Part {
        let from = (a.data.is_none() && !a.id.is_empty()).then(|| (msg.to_string(), a.id.clone()));
        let cid = if a.inline { a.content_id.clone().unwrap_or_default() } else { String::new() };
        Part { name: a.filename.clone(), mime: a.mime.clone(), data: Arc::new(a.data.clone().unwrap_or_default()), cid, id: random(), from, size: a.size, of: msg.to_string() }
    }

    pub fn is_file(&self) -> bool {
        self.cid.is_empty()
    }
}

/// Never 0, and small enough to survive JSON readers that only know floating point numbers.
pub fn random() -> u64 {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    (u64::from_le_bytes(b) >> 12) | 1
}

fn plain_ascii(s: &str) -> bool {
    s.bytes().all(|b| (0x20..0x7f).contains(&b)) && !s.contains("=?")
}

/// Breaks a long header at its spaces. `used`: how much of the first line is taken.
fn fold(s: &str, used: usize) -> String {
    let (mut out, mut col, mut word) = (String::new(), used, String::new());
    let mut put = |w: &str| {
        if col + w.len() > 76 && col > 1 && w.starts_with(' ') && !w.trim().is_empty() {
            out.push_str("\r\n");
            col = 0;
        }
        out.push_str(w);
        col += w.len();
    };
    for c in s.chars() {
        if c == ' ' {
            put(&word);
            word.clear();
        }
        word.push(c);
    }
    put(&word);
    out
}

/// Text with any letters in it as RFC 2047 words, none longer than the 75 characters allowed.
fn words(s: &str, used: usize) -> String {
    let mut out = String::new();
    let mut room = 76usize.saturating_sub(used);
    if room < 12 + 8 {
        out.push_str("\r\n ");
        room = 75;
    }
    let mut chunk = String::new();
    let mut first = true;
    let mut put = |chunk: &str| {
        if !first {
            out.push_str("\r\n ");
        }
        first = false;
        out.push_str(&format!("=?UTF-8?B?{}?=", b64(chunk.as_bytes())));
    };
    for c in s.chars() {
        if (chunk.len() + c.len_utf8()).div_ceil(3) * 4 + 12 > room {
            put(&chunk);
            chunk.clear();
            room = 75;
        }
        chunk.push(c);
    }
    put(&chunk);
    out
}

/// How far along its last line a piece of a header is.
fn column(s: &str) -> usize {
    s.rsplit("\r\n").next().unwrap_or(s).len()
}

/// Subject and the like: any text, on one line.
fn text_header(name: &str, value: &str) -> String {
    let value = value.split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    let used = name.len() + 2;
    format!("{name}: {}\r\n", if plain_ascii(&value) { fold(&value, used) } else { words(&value, used) })
}

/// Message ids and the like: words that mustn't be changed.
fn id_header(name: &str, value: &str) -> String {
    format!("{name}: {}\r\n", fold(&value.split_whitespace().collect::<Vec<_>>().join(" "), name.len() + 2))
}

fn address_header(name: &str, list: &[Address]) -> String {
    let mut out = format!("{name}: ");
    for (i, a) in list.iter().enumerate() {
        let email = a.ascii();
        let mail = |lead: &str| if a.name.is_empty() { format!("{lead}{email}") } else { format!("{lead}<{email}>") };
        // about how much it takes; the next line if there's not enough room for that
        let long = a.name.len() * if plain_ascii(&a.name) { 1 } else { 2 } + a.email.len() + 6;
        if i > 0 {
            out.push_str(if column(&out) + long > 76 { ",\r\n " } else { ", " });
        }
        if !a.name.is_empty() {
            let used = column(&out);
            out.push_str(&if plain_ascii(&a.name) { crate::model::quoted(&a.name) } else { words(&a.name, used) });
            out.push_str(if column(&out) + a.email.len() + 4 > 76 { "\r\n " } else { " " });
        }
        out.push_str(&mail(""));
    }
    out + "\r\n"
}

pub struct Outgoing {
    pub from: Address,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    /// all of its text; without HTML it goes as plain text only
    pub html: Option<String>,
    pub text: String,
    pub in_reply_to: String,
    pub references: String,
    pub files: Vec<Part>,
    /// an emoji reaction: the body is just the emoji, plus Gmail's reaction part
    pub reaction: Option<String>,
    /// the answer to an invitation (see ics.rs)
    pub calendar: Option<String>,
}

/// Bytes as base64 in lines of 76.
fn b64_lines(out: &mut String, data: &[u8]) {
    out.reserve(data.len() / 57 * 78 + 80);
    for line in data.chunks(57) {
        base64::engine::general_purpose::STANDARD.encode_string(line, out);
        out.push_str("\r\n");
    }
    if data.is_empty() {
        out.push_str("\r\n");
    }
}

/// The Content-IDs of the pictures some HTML shows.
pub fn cids(html: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = html;
    while let Some(p) = rest.find("cid:") {
        rest = &rest[p + 4..];
        let end = rest.find(['"', '\'', ')', '>', '<', ' ', '\n', '\r', '&']).unwrap_or(rest.len());
        let id = String::from_utf8_lossy(&percent_decode(&rest[..end])).into_owned();
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn boundary() -> String {
    let mut b = [0u8; 12];
    let _ = getrandom::fill(&mut b);
    format!("gmailrs_{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "vcf" => "text/vcard",
        "md" => "text/markdown",
        "xml" => "text/xml",
        "json" => "application/json",
        "eml" => "message/rfc822",
        "epub" => "application/epub+zip",
        "rar" => "application/vnd.rar",
        "7z" => "application/x-7z-compressed",
        "gz" | "tgz" => "application/gzip",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        _ => "application/octet-stream",
    }
}

/// One typed line as HTML the way Gmail's composer writes it: extra spaces and tabs kept
/// (HTML would squeeze them into one), web addresses and email addresses made into links.
pub fn line_html(line: &str, at_start: bool) -> String {
    let esc = crate::html::escape;
    let mut out = String::new();
    let mut at_start = at_start;
    let mut plain = |out: &mut String, mut rest: &str| while !rest.is_empty() {
        let ws = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        if ws > 0 {
            let mut n = 0;
            for c in rest[..ws].chars() {
                n += if c == '\t' { 4 } else { 1 };
            }
            // a single space between words stays a space; anything more is kept with &nbsp;
            for i in 0..n {
                out.push_str(if !at_start && i == 0 && (n == 1 || i < n - 1) { " " } else { "&nbsp;" });
            }
            rest = &rest[ws..];
            continue;
        }
        at_start = false;
        let end = rest.find([' ', '\t']).unwrap_or(rest.len());
        out.push_str(&esc(&rest[..end]));
        rest = &rest[end..];
    };
    let mut last = 0;
    for (r, to) in crate::weblinks::find(line) {
        plain(&mut out, &line[last..r.start]);
        last = r.end;
        out.push_str(&format!("<a href=\"{}\">", esc(&to)));
        plain(&mut out, &line[r]);
        out.push_str("</a>");
    }
    plain(&mut out, &line[last..]);
    out
}

/// The addresses in a line that become links in the mail: from which character to which.
pub fn web_words(line: &str) -> Vec<(usize, usize)> {
    let n = |k: usize| line[..k].chars().count();
    crate::weblinks::find(line).into_iter().map(|(r, _)| (n(r.start), n(r.end))).collect()
}

/// Escaped text with its extra spaces kept, and nothing turned into a link.
pub fn spaces_html(s: &str, at_start: bool) -> String {
    let mut out = String::new();
    let mut gap = at_start;
    for c in s.chars() {
        if c == ' ' {
            out.push_str(if gap { "&nbsp;" } else { " " });
            gap = true;
        } else {
            out.push_str(&crate::html::escape(&c.to_string()));
            gap = false;
        }
    }
    out
}

/// The typed text as HTML (line breaks kept, links made clickable, right-to-left lines marked).
pub fn text_to_html(s: &str) -> String {
    let mut out = String::new();
    for line in s.split('\n') {
        let esc = line_html(line, true);
        let dir = if crate::bidi::starts_rtl(line) { " dir=\"rtl\"" } else { "" };
        if line.trim().is_empty() {
            out.push_str("<div><br></div>");
        } else {
            out.push_str(&format!("<div{dir}>{esc}</div>"));
        }
    }
    out
}

/// `name="report.pdf"` for a Content-Type or Content-Disposition, written the way Gmail does it
/// (every mail program reads that; the newer way, `name*=`, not).
fn file_name(key: &str, name: &str) -> String {
    let name: String = name.chars().map(|c| if c == '"' || c == '\\' { '\'' } else { c }).filter(|c| !c.is_control()).collect();
    if plain_ascii(&name) { format!("{key}=\"{name}\"") } else { format!("{key}=\"{}\"", words(&name, 40)) }
}

/// Builds the message (RFC 5322) for Gmail.
pub fn build(o: &Outgoing) -> Vec<u8> {
    let mut h = address_header("From", std::slice::from_ref(&o.from));
    for (name, list) in [("To", &o.to), ("Cc", &o.cc), ("Bcc", &o.bcc)] {
        if !list.is_empty() {
            h += &address_header(name, list);
        }
    }
    h += &text_header("Subject", &o.subject);
    if !o.in_reply_to.trim().is_empty() {
        h += &id_header("In-Reply-To", &o.in_reply_to);
    }
    if !o.references.trim().is_empty() {
        // a very long conversation: its start and its end are what programs look at
        let all: Vec<&str> = o.references.split_whitespace().collect();
        let some = if all.len() > 40 { [&all[..1], &all[all.len() - 39..]].concat() } else { all };
        h += &id_header("References", &some.join(" "));
    }
    h += &format!("Date: {}\r\n", chrono::Local::now().to_rfc2822());
    h += "MIME-Version: 1.0\r\n";

    debug_assert!(!o.files.iter().any(|p| p.from.is_some()), "sent without a file");
    // pictures the text shows go with it; the ones nothing shows any more stay behind
    let shown = o.html.as_deref().map(cids).unwrap_or_default();
    let pictures: Vec<&Part> = o.files.iter().filter(|p| shown.contains(&p.cid)).collect();
    let files: Vec<&Part> = o.files.iter().filter(|p| p.is_file()).collect();

    let alt_b = boundary();
    let mut body = format!("Content-Type: multipart/alternative; boundary=\"{alt_b}\"\r\n\r\n");
    let part = |body: &mut String, kind: &str, text: &str| {
        *body += &format!("--{alt_b}\r\nContent-Type: {kind}; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        b64_lines(body, text.as_bytes());
    };
    part(&mut body, "text/plain", &o.text.replace('\n', "\r\n"));
    // Gmail's order for reactions: plain text, the reaction, then HTML (some mail apps show only
    // the first part, some only the last)
    if let Some(e) = &o.reaction {
        part(&mut body, "text/vnd.google.email-reaction+json", &serde_json::json!({ "version": 1, "emoji": e }).to_string());
    }
    if let Some(html) = &o.html {
        part(&mut body, "text/html", html);
    }
    if let Some(c) = &o.calendar {
        part(&mut body, "text/calendar; method=REPLY", c);
    }
    body += &format!("--{alt_b}--\r\n");
    if !pictures.is_empty() {
        body = wrap("related", body, &pictures);
    }
    if !files.is_empty() {
        body = wrap("mixed", body, &files);
    }
    h += &body;
    h.into_bytes()
}

/// A mail inside a mail has to be sent the way it is, not encoded (RFC 2046), or other mail apps
/// can't open it. None: it can't (its text is in an old encoding, or its lines are too long).
fn as_it_is(mail: &[u8]) -> Option<String> {
    let t = std::str::from_utf8(mail).ok().filter(|t| !t.contains('\0'))?;
    let mut out = String::with_capacity(t.len() + 64);
    for l in t.strip_suffix('\n').unwrap_or(t).split('\n') {
        let l = l.strip_suffix('\r').unwrap_or(l);
        if l.len() > 998 || l.contains('\r') {
            return None;
        }
        out += l;
        out += "\r\n";
    }
    Some(out)
}

/// `first` (headers and all) and then the files, as one multipart.
fn wrap(kind: &str, first: String, files: &[&Part]) -> String {
    let b = boundary();
    let mut out = String::with_capacity(first.len() + files.iter().map(|p| p.data.len() / 57 * 78 + 1000).sum::<usize>());
    out += &format!("Content-Type: multipart/{kind}; boundary=\"{b}\"\r\n\r\n--{b}\r\n{first}");
    for p in files {
        let mime = if p.mime.contains('/') && plain_ascii(&p.mime) { p.mime.as_str() } else { "application/octet-stream" };
        // (without it a text file in Hebrew comes out as gibberish at the other end)
        let charset = if mime.starts_with("text/") && std::str::from_utf8(&p.data).is_ok() { "charset=\"UTF-8\"; " } else { "" };
        let mail = if mime == "message/rfc822" { as_it_is(&p.data) } else { None };
        out += &format!("--{b}\r\nContent-Type: {mime}; {charset}{}\r\n", file_name("name", &p.name));
        out += &format!("Content-Disposition: {}; {}\r\n", if p.is_file() { "attachment" } else { "inline" }, file_name("filename", &p.name));
        out += &format!("Content-Transfer-Encoding: {}\r\n", mail.as_ref().map_or("base64", |m| if m.is_ascii() { "7bit" } else { "8bit" }));
        if !p.is_file() {
            out += &format!("Content-ID: <{0}>\r\nX-Attachment-Id: {0}\r\n", p.cid);
        }
        out += "\r\n";
        match mail {
            Some(m) => out += &m,
            None => b64_lines(&mut out, &p.data),
        }
    }
    out + &format!("--{b}--\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words() {
        assert_eq!(decode_words("=?UTF-8?B?16nXnNeV150=?="), "שלום");
        assert_eq!(decode_words("=?iso-8859-1?Q?caf=E9?= time"), "café time");
    }
    #[test]
    fn typed_text_to_html() {
        assert_eq!(line_html("hi there", true), "hi there");
        assert_eq!(line_html("a   b", true), "a &nbsp;&nbsp;b");
        assert_eq!(line_html("  indented", true), "&nbsp;&nbsp;indented");
        assert_eq!(line_html("see https://example.com/x?a=1&b=2.", true), "see <a href=\"https://example.com/x?a=1&amp;b=2\">https://example.com/x?a=1&amp;b=2</a>.");
        assert_eq!(line_html("www.google.com", true), "<a href=\"http://www.google.com\">www.google.com</a>");
        assert_eq!(line_html("mail dana@example.com, thanks", true), "mail <a href=\"mailto:dana@example.com\">dana@example.com</a>, thanks");
        assert_eq!(line_html("<b>not bold</b>", true), "&lt;b&gt;not bold&lt;/b&gt;");
        assert_eq!(line_html("שלום עולם", true), "שלום עולם");
    }
    #[test]
    fn addresses() {
        let a = parse_addresses("\"Levi, Ron\" <r@y.com>, d@x.com");
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].name, "Levi, Ron");
        assert_eq!(a[1].email, "d@x.com");
    }
    #[test]
    fn signed_and_encrypted() {
        let h = |list: &[(&str, &str)]| list.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect::<Vec<_>>();
        let good = h(&[
            ("Received", "by 2002:a05:7300:1234 with SMTP id abc; Thu, 24 Dec 2026 01:00:00 -0800 (PST)"),
            ("Received", "from out-1.shop.example (out-1.shop.example. [192.0.2.1])\r\n        by mx.google.com with ESMTPS id x1\r\n        for <me@example.com>\r\n        (version=TLS1_3 cipher=TLS_AES_256_GCM_SHA384 bits=256/256);\r\n        Thu, 24 Dec 2026 01:00:00 -0800 (PST)"),
            ("Authentication-Results", "mx.google.com;\r\n       dkim=pass header.i=@mailer.example header.s=s1 header.b=abc;\r\n       dkim=pass header.i=@shop.example header.s=s2 header.b=def;\r\n       spf=pass (google.com: domain of x@mailer.example designates 192.0.2.1 as permitted sender) smtp.mailfrom=x@mailer.example"),
            ("Authentication-Results", "mx.google.com; dkim=pass header.i=@bank.example"),
        ]);
        assert_eq!(signed_by(&good, "news@mail.shop.example"), "shop.example");
        assert_eq!(signed_by(&good, "someone@else.example"), "mailer.example");
        assert_eq!(encrypted(&good), Some(true));
        // a bad signature, a header of the sender's own, and no encryption
        let bad = h(&[
            ("Received", "from old.example (old.example. [192.0.2.2]) by mx.google.com with ESMTP id x2 for <me@example.com>; Thu, 24 Dec 2026 01:00:00 -0800 (PST)"),
            ("Authentication-Results", "mx.google.com; dkim=fail header.i=@old.example header.s=s1 header.b=abc; spf=neutral"),
        ]);
        assert_eq!((signed_by(&bad, "a@old.example").as_str(), encrypted(&bad)), ("", Some(false)));
        let forged = h(&[("Authentication-Results", "mail.evil.example; dkim=pass header.i=@bank.example")]);
        assert_eq!((signed_by(&forged, "a@bank.example").as_str(), encrypted(&forged)), ("", None));
    }
    #[test]
    fn nobody_gets_lost() {
        let got = |s: &str| parse_addresses(s).into_iter().map(|a| format!("{}|{}", a.name, a.email)).collect::<Vec<_>>();
        // quotation marks inside a name, as in Hebrew abbreviations
        assert_eq!(got("עו\"ד דנה לוי <dana@x.com>, Ron <ron@y.com>"), ["עו\"ד דנה לוי|dana@x.com", "Ron|ron@y.com"]);
        assert_eq!(got("\"עו\"ד דנה\" <dana@x.com>, a@b.com, חברה בע\"מ <c@d.com>"), ["עו\"ד דנה|dana@x.com", "|a@b.com", "חברה בע\"מ|c@d.com"]);
        assert_eq!(got("\"Dana \\\"Dee\\\" Levi\" <dana@x.com>"), ["Dana \"Dee\" Levi|dana@x.com"]);
        // commas in names without quotes (Outlook)
        assert_eq!(got("Levi, Ron <r@y.com>, Cohen, Dana <d@y.com>"), ["Levi, Ron|r@y.com", "Cohen, Dana|d@y.com"]);
    }
}
