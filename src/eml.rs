//! Mails that come as files: an attached one opens in the app, as in Gmail. It's read into the
//! JSON Gmail's API gives for a mail, so that everything the app knows about mails holds for it.

use crate::mime;
use crate::model::Message;
use serde_json::{Value, json};

/// Mails in mails in mails…: nobody means it when it goes deeper than this.
const DEEP: usize = 30;

/// A mail from its file. It never fails: what isn't a mail comes out as the text it is.
pub fn read(raw: &[u8]) -> Message {
    let mut rest = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(raw);
    // empty lines before it, and the "From dana@x.com Thu Dec 24 10:00:00 2026" of mailbox files
    loop {
        let (l, after) = line(rest);
        if after.is_empty() || !(l.trim_ascii().is_empty() || l.starts_with(b"From ") || l.starts_with(b">From ")) {
            break;
        }
        rest = after;
    }
    let payload = part(rest, "text/plain", 0);
    let header = |name: &str| payload["headers"].as_array().into_iter().flatten().find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))).and_then(|h| h["value"].as_str());
    // (one that was never sent has no date; the last server that had it wrote one down)
    let when = header("Date").and_then(date).or_else(|| header("Received")?.rsplit_once(';').and_then(|x| date(x.1)));
    mime::message(&json!({ "payload": payload, "internalDate": when.unwrap_or(0) }))
}

/// The first of a mail's headers with this name.
pub fn header(raw: &[u8], name: &str) -> String {
    let (h, _) = head(raw);
    h.iter().find(|x| x.0.eq_ignore_ascii_case(name)).map(|x| String::from_utf8_lossy(&x.1).trim().to_string()).unwrap_or_default()
}

/// "Thu, 24 Dec 2026 10:00:00 +0200 (IST)" in milliseconds since 1970.
fn date(s: &str) -> Option<i64> {
    let s = s.split('(').next()?;
    // (without the weekday: some programs get it wrong)
    let words: Vec<&str> = s.rsplit(',').next()?.split_whitespace().collect();
    let read = |s: &str| chrono::DateTime::parse_from_rfc2822(s).ok().map(|d| d.timestamp_millis());
    read(&words.join(" ")).or_else(|| read(&format!("{} +0000", words.get(..4)?.join(" "))))
}

/// The first line without its end, and what comes after it.
fn line(b: &[u8]) -> (&[u8], &[u8]) {
    let n = b.iter().position(|c| *c == b'\n');
    let (l, after) = n.map_or((b, &b[b.len()..]), |n| (&b[..n], &b[n + 1..]));
    (l.strip_suffix(b"\r").unwrap_or(l), after)
}

/// A part's headers (with the lines of each put together), and its body.
fn head(raw: &[u8]) -> (Vec<(String, Vec<u8>)>, &[u8]) {
    let mut out: Vec<(String, Vec<u8>)> = vec![];
    let mut rest = raw;
    while !rest.is_empty() {
        let (l, after) = line(rest);
        if l.is_empty() {
            return (out, after);
        }
        if let (b' ' | b'\t', Some(h)) = (l[0], out.last_mut()) {
            h.1.push(b' ');
            h.1.extend(l.trim_ascii());
        } else {
            let name = l.iter().position(|b| *b == b':').map(|n| l[..n].trim_ascii_end()).filter(|n| !n.is_empty() && n.iter().all(|b| b.is_ascii_graphic()));
            // (no header: the text begins here, without the empty line before it)
            let Some(name) = name else { break };
            let value = &l[l.iter().position(|b| *b == b':').unwrap_or(0) + 1..];
            out.push((String::from_utf8_lossy(name).into_owned(), value.trim_ascii().to_vec()));
        }
        rest = after;
    }
    (out, rest)
}

/// Letters that are in a header as they are, though they may not: in the character set of the text.
fn letters(b: Vec<u8>, charset: &str) -> String {
    let cs = if charset.is_empty() || charset.eq_ignore_ascii_case("utf-8") || charset.eq_ignore_ascii_case("us-ascii") { "windows-1252" } else { charset };
    String::from_utf8(b).unwrap_or_else(|e| mime::decode_charset(e.as_bytes(), cs))
}

/// A part, and all that's in it, in the shape of Gmail's `payload`.
fn part(raw: &[u8], usual: &str, depth: usize) -> Value {
    let (h, body) = head(raw);
    let find = |name: &str| h.iter().find(|x| x.0.eq_ignore_ascii_case(name)).map(|x| x.1.clone()).unwrap_or_default();
    let charset = mime::param(&String::from_utf8_lossy(&find("Content-Type")), "charset");
    let get = |name: &str| letters(find(name), &charset);
    let kind = get("Content-Type");
    let mut mime = kind.split([';', ' ']).next().unwrap_or("").to_ascii_lowercase();
    if !mime.contains('/') {
        mime = usual.to_string();
    }
    let mut name = mime::param(&get("Content-Disposition"), "filename");
    if name.is_empty() {
        name = mime::param(&kind, "name");
    }
    let headers: Vec<Value> = h.iter().map(|(n, v)| json!({ "name": n, "value": letters(v.clone(), &charset) })).collect();
    if mime.starts_with("multipart/") {
        let usual = if mime == "multipart/digest" { "message/rfc822" } else { "text/plain" };
        let parts = if depth < DEEP { pieces(body, mime::param(&kind, "boundary").trim_end()) } else { vec![] };
        if !parts.is_empty() {
            let parts: Vec<Value> = parts.into_iter().map(|p| part(p, usual, depth + 1)).collect();
            return json!({ "mimeType": mime, "filename": name, "headers": headers, "parts": parts });
        }
        // no telling where its parts begin: all of it as text
        mime = "text/plain".into();
    }
    let data = decoded(body, &get("Content-Transfer-Encoding"));
    if mime == "message/rfc822" && name.is_empty() {
        let inner = head(&data).0.into_iter().find(|x| x.0.eq_ignore_ascii_case("Subject"));
        name = mime::eml_name(&mime::decode_words(&letters(inner.map(|x| x.1).unwrap_or_default(), "")));
    }
    json!({ "mimeType": mime, "filename": name, "headers": headers, "body": { "size": data.len(), "data": mime::b64url(&data) } })
}

/// The parts of a body: what's between the lines with its boundary. The last of those lines may
/// be missing, when a mail was cut off.
fn pieces<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let mut mark = format!("--{boundary}").into_bytes();
    if boundary.is_empty() {
        // it isn't told: then it's the first line that looks like one
        let mut rest = body;
        while !rest.is_empty() {
            let (l, after) = line(rest);
            if l.len() > 2 && l.starts_with(b"--") {
                mark = l.trim_ascii_end().to_vec();
                break;
            }
            rest = after;
        }
        if mark.len() == 2 {
            return vec![];
        }
    }
    let (mut out, mut from, mut at) = (vec![], None::<usize>, 0);
    while at < body.len() {
        let end = body[at..].iter().position(|b| *b == b'\n').map_or(body.len(), |n| at + n + 1);
        let tail = body[at..end].trim_ascii_end().strip_prefix(mark.as_slice());
        if let Some(tail @ (b"" | b"--")) = tail {
            if let Some(f) = from {
                // (the line end before it is a part of the boundary)
                let to = if body[..at].ends_with(b"\r\n") { at - 2 } else { at - 1 };
                out.push(&body[f..to.max(f)]);
            }
            if !tail.is_empty() {
                return out;
            }
            from = Some(end);
        }
        at = end;
    }
    out.extend(from.map(|f| &body[f..]));
    out
}

/// A body without what was done to get it through the mail.
fn decoded(body: &[u8], how: &str) -> Vec<u8> {
    match how.split([';', ' ', '(']).next().unwrap_or("").to_ascii_lowercase().as_str() {
        "base64" => base64(body),
        "quoted-printable" => mime::qp_bytes(body, true),
        _ => body.to_vec(),
    }
}

/// Base64 as it's found in mails: lines that aren't any of it (what mailing lists add at the end)
/// are left out, and it may end anywhere.
fn base64(b: &[u8]) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity(b.len() / 4 * 3 + 3);
    let (mut held, mut bits) = (0u32, 0);
    let mut rest = b;
    while !rest.is_empty() {
        let (l, after) = line(rest);
        rest = after;
        let l = l.trim_ascii();
        if !l.iter().all(|c| *c == b'=' || value(*c).is_some()) {
            continue;
        }
        for c in l {
            match value(*c) {
                Some(v) => {
                    held = held << 6 | v as u32;
                    bits += 6;
                    if bits >= 8 {
                        bits -= 8;
                        out.push((held >> bits) as u8);
                    }
                }
                // the end; more of it can follow, from the start again
                None => (held, bits) = (0, 0),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(m: &Message) -> Vec<(&str, &str, &[u8])> {
        m.attachments.iter().map(|a| (a.filename.as_str(), a.mime.as_str(), a.data.as_deref().unwrap_or(b"?"))).collect()
    }

    #[test]
    fn the_app_reads_what_it_writes() {
        let png = [0x89, b'P', b'N', b'G', 0, 255, 254, 13, 10];
        let all = mime::Outgoing {
            from: mime::parse_address("\"Levi, Dana\" <dana@x.com>").unwrap(),
            to: mime::parse_addresses("Noa <noa@x.com>, רון <ron@x.com>"),
            cc: mime::parse_addresses("a@x.com"),
            bcc: vec![],
            subject: "שלום, and a subject that is much longer than a line of a mail is allowed to be, so that it's cut".into(),
            html: Some("<div dir=\"rtl\">שלום <b>לכם</b> = 1 ü</div><img src=\"cid:pic1\">".into()),
            text: "שלום לכם = 1 ü\n.\nFrom here".into(),
            in_reply_to: "<1@x.com>".into(),
            references: "<0@x.com> <1@x.com>".into(),
            files: vec![mime::Part::new("תוכנית; the \"plan\".pdf", "application/pdf", (0..=255).collect()), mime::Part { cid: "pic1".into(), ..mime::Part::new("a.png", "image/png", png.to_vec()) }],
            reaction: None,
            calendar: None,
        };
        let m = read(&mime::build(&all));
        assert_eq!((m.from.name.as_str(), m.from.email.as_str()), ("Levi, Dana", "dana@x.com"));
        assert_eq!(m.to.iter().map(|a| a.full()).collect::<Vec<_>>(), ["Noa <noa@x.com>", "רון <ron@x.com>"]);
        assert_eq!((m.cc.len(), m.subject.as_str()), (1, all.subject.as_str()));
        assert_eq!((m.in_reply_to.as_str(), m.references.as_str()), ("<1@x.com>", "<0@x.com> <1@x.com>"));
        assert_eq!(m.html.as_deref().map(str::trim), all.html.as_deref());
        assert_eq!(m.text.as_deref().map(|t| t.trim().replace("\r\n", "\n")), Some(all.text.clone()));
        let pdf: Vec<u8> = (0..=255).collect();
        let mut got = files(&m);
        got.sort();
        assert_eq!(got, [("a.png", "image/png", &png[..]), ("תוכנית; the 'plan'.pdf", "application/pdf", &pdf[..])]);
        assert!(m.attachments.iter().any(|a| a.inline && a.content_id.as_deref() == Some("pic1")));
    }

    #[test]
    fn nested_and_cut_off() {
        // parts in parts, only LF, text around them, no end of the outer one, boundaries that
        // begin alike
        let raw = "\n\nFrom dana@x.com Thu Dec 24 10:00:00 2026\nFrom: Dana <dana@x.com>\nSubject: One\n  two\n\tthree\nDate: Mon, 24 Dec 2026 10:00:00 +0200 (IST)\nContent-Type: multipart/mixed;\n\tboundary=\"b\"\n\nThis is a mail in parts.\n--b\nContent-Type: multipart/alternative; boundary=bb\n\n--bb\nContent-Type: text/plain; charset=utf-8\n\nplain -- text\n--bbb\n--bb  \nContent-Type: text/html; charset=\"utf-8\"\nContent-Transfer-Encoding: quoted-printable\n\n<p>one=20=\ntwo =D7=A9</p>\n--bb--\nnot this\n--b\nContent-Type: text/csv; name=\"a;b.csv\"\nContent-Disposition: attachment\n\n1;2\n--b\n\nno headers at all\n";
        let m = read(raw.as_bytes());
        assert_eq!((m.subject.as_str(), m.from.email.as_str()), ("One two three", "dana@x.com"));
        assert_eq!(m.date, 1_798_099_200_000, "the weekday is wrong, the date isn't");
        assert_eq!(m.html.as_deref(), Some("<p>one two ש</p>"));
        assert_eq!(m.text.as_deref(), Some("plain -- text\n--bbb\nno headers at all\n"));
        assert_eq!(files(&m), [("a;b.csv", "text/csv", &b"1;2"[..])]);
        // an empty part, and one right at the end
        assert_eq!(pieces(b"--b\r\n--b\r\nx\r\n--b", "b"), [&b""[..], b"x", b""]);
        assert_eq!(pieces(b"no parts", "b"), Vec::<&[u8]>::new());
        // a boundary nobody told
        assert_eq!(pieces(b"hello\n--one\na\n--one--\n", ""), [b"a"]);
    }

    #[test]
    fn old_character_sets() {
        let mut raw = b"From: ".to_vec();
        let word = |w: &str| encoding_rs::WINDOWS_1255.encode(w).0.into_owned();
        raw.extend(word("דנה"));
        raw.extend(b" <dana@x.com>\r\nSubject: ");
        raw.extend(word("שלום לך"));
        raw.extend(b"\r\nContent-Type: text/plain; charset=windows-1255 (Hebrew)\r\nContent-Transfer-Encoding: 8bit\r\n\r\n");
        raw.extend(word("מה נשמע?"));
        let m = read(&raw);
        assert_eq!((m.from.name.as_str(), m.subject.as_str(), m.text.as_deref()), ("דנה", "שלום לך", Some("מה נשמע?")));
        // the same letters in the ways they may be in there
        let m = read(b"Subject: =?windows-1255?Q?=F9=EC=E5=ED?= =?windows-1255?B?7Pc=?=\r\nContent-Type: application/x; name*0*=utf-8''%D7%A9%D7%9C; name*1*=%D7%95%D7%9D%20; name*2=\"one.bin\"\r\nContent-Transfer-Encoding: BASE64\r\n\r\nSGVs\r\nbG8=\r\n_____________\r\nour mailing list\r\n");
        assert_eq!(m.subject, "שלוםלק");
        assert_eq!(files(&m), [("שלום one.bin", "application/x", &b"Hello"[..])]);
        assert_eq!(base64(b"SGk=SGk="), b"HiHi");
        assert_eq!(base64(b"SGVsbG"), b"Hell");
    }

    #[test]
    fn mails_in_it() {
        let deepest = "Subject: =?utf-8?B?16nXnNeV150=?= three\r\n\r\nthe third";
        let second = format!("From: Ron <ron@x.com>\r\nSubject: two\r\nContent-Type: multipart/mixed; boundary=2\r\n\r\n--2\r\n\r\nthe second\r\n--2\r\nContent-Type: message/rfc822\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--2--\r\n", base64_of(deepest));
        let first = format!("Subject: one\r\nContent-Type: multipart/mixed; boundary=1\r\n\r\n--1\r\n\r\nthe first\r\n--1\r\nContent-Type: message/rfc822; name=\"FW: two\"\r\n\r\n{second}\r\n--1--\r\n");
        let m = read(first.as_bytes());
        assert_eq!((m.subject.as_str(), m.text.as_deref()), ("one", Some("the first")));
        assert_eq!(files(&m), [("FW: two", "message/rfc822", second.as_bytes())]);
        let m = read(m.attachments[0].data.as_deref().unwrap());
        assert_eq!((m.subject.as_str(), m.text.as_deref()), ("two", Some("the second")));
        assert_eq!(files(&m), [("שלום three.eml", "message/rfc822", deepest.as_bytes())]);
        let m = read(m.attachments[0].data.as_deref().unwrap());
        assert_eq!((m.subject.as_str(), m.text.as_deref(), m.date), ("שלום three", Some("the third"), 0));
    }

    fn base64_of(s: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    #[test]
    fn what_is_not_a_mail() {
        assert_eq!(read(b"").text.as_deref(), Some(""));
        assert_eq!(read(b"just a text\nof two lines").text.as_deref(), Some("just a text\nof two lines"));
        // bytes of anything: it only has to survive that
        let mut x = 7u32;
        for n in 0..300 {
            let some = b"-:;=\r\n \"b*'%?/A\xff";
            let mut any = || {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                some[(x >> 16) as usize % some.len()]
            };
            let raw: Vec<u8> = (0..n * 3).map(|_| any()).collect();
            read(&raw);
            read(&[b"Content-Type: multipart/mixed; boundary=b\n\n--b\n", raw.as_slice(), b"\n--b\n"].concat());
        }
        // parts in parts without an end
        let deep: String = (0..200).map(|i| format!("Content-Type: multipart/mixed; boundary=x{i}x\r\n\r\n--x{i}x\r\n")).collect();
        read(deep.as_bytes());
    }

    #[test]
    fn dates() {
        for (s, want) in [
            ("Thu, 24 Dec 2026 10:00:00 +0200", 1_798_099_200_000),
            ("24 Dec 2026 08:00:00 GMT", 1_798_099_200_000),
            ("24 Dec 26 08:00 +0000", 1_798_099_200_000),
            ("Thu, 24 Dec 2026  08:00:00 WHAT", 1_798_099_200_000),
            ("Thu, 24 Dec 2026 08:00:00", 1_798_099_200_000),
        ] {
            assert_eq!(date(s), Some(want), "{s}");
        }
        assert_eq!((date("yesterday"), date("")), (None, None));
        let m = read(b"Received: from a by b; Thu, 24 Dec 2026 08:00:00 +0000\r\nReceived: from c by a; Thu, 24 Dec 2026 07:00:00 +0000\r\n\r\nx");
        assert_eq!(m.date, 1_798_099_200_000);
    }
}
