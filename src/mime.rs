//! Mail formats: Gmail's message JSON (headers + MIME part tree) in, RFC 5322 messages out.

use crate::model::{Address, Attachment, Message, MsgMeta, ThreadSummary};
use base64::Engine;
use serde_json::Value;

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
    let mut rest = s;
    let mut last_was_word = false;
    while let Some(start) = rest.find("=?") {
        let before = &rest[..start];
        if !(last_was_word && before.trim().is_empty()) {
            out.push_str(before);
        }
        let after = &rest[start + 2..];
        let parts: Vec<&str> = after.splitn(3, '?').collect();
        if parts.len() < 3 {
            out.push_str(&rest[start..]);
            return out;
        }
        let (charset, enc, tail) = (parts[0], parts[1], parts[2]);
        let Some(end) = tail.find("?=") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let text = &tail[..end];
        let bytes = if enc.eq_ignore_ascii_case("b") {
            base64::engine::general_purpose::STANDARD.decode(text.trim_end_matches('=')).or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(text.trim_end_matches('='))).unwrap_or_default()
        } else {
            qp_decode(&text.replace('_', " "), false)
        };
        out.push_str(&decode_charset(&bytes, charset.split('*').next().unwrap_or(charset)));
        rest = &tail[end + 2..];
        last_was_word = true;
    }
    out.push_str(rest);
    out
}

pub fn qp_decode(s: &str, soft_breaks: bool) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            if soft_breaks && i + 1 < b.len() && (b[i + 1] == b'\n' || b[i + 1] == b'\r') {
                i += if i + 2 < b.len() && b[i + 1] == b'\r' && b[i + 2] == b'\n' { 3 } else { 2 };
                continue;
            }
            if i + 2 < b.len() {
                if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// HTML entities in Gmail's snippets ("&#39;", "&amp;").
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    crate::html::decode_entities(s)
}

/// Splits an address list ("Dana <d@x.com>, \"Levi, Ron\" <r@y.com>") into addresses.
pub fn parse_addresses(s: &str) -> Vec<Address> {
    let s = decode_words(s);
    let mut parts = vec![];
    let (mut cur, mut quoted, mut angle) = (String::new(), false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c)
            }
            '<' if !quoted => {
                angle = true;
                cur.push(c)
            }
            '>' if !quoted => {
                angle = false;
                cur.push(c)
            }
            ',' | ';' if !quoted && !angle => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    parts.into_iter().filter_map(|p| parse_address(&p)).collect()
}

pub fn parse_address(p: &str) -> Option<Address> {
    let p = p.trim();
    if p.is_empty() {
        return None;
    }
    if let (Some(a), Some(b)) = (p.rfind('<'), p.rfind('>')) {
        if a < b {
            let email = p[a + 1..b].trim().to_string();
            let name = p[..a].trim().trim_matches('"').trim().replace("\\\"", "\"");
            return Some(Address { name, email });
        }
    }
    Some(Address { name: String::new(), email: p.trim_matches(|c| c == '"' || c == '<' || c == '>').to_string() })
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

/// A parameter of a header value (`charset` in `text/html; charset="utf-8"`).
pub fn param(value: &str, name: &str) -> String {
    for part in value.split(';').skip(1) {
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            if k.eq_ignore_ascii_case(name) || k.eq_ignore_ascii_case(&format!("{name}*")) {
                let v = v.trim().trim_matches('"');
                // RFC 2231: utf-8''name%20here
                if k.ends_with('*') {
                    if let Some((cs, rest)) = v.split_once("''") {
                        let bytes = percent_decode(rest);
                        return decode_charset(&bytes, cs);
                    }
                }
                return decode_words(v);
            }
        }
    }
    String::new()
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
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

fn labels_of(v: &Value) -> Vec<String> {
    v.get("labelIds").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn date_of(v: &Value) -> i64 {
    v.get("internalDate").and_then(|d| d.as_str().and_then(|s| s.parse().ok()).or_else(|| d.as_i64())).unwrap_or(0)
}

/// One message of a `format=metadata` answer.
pub fn meta(v: &Value) -> MsgMeta {
    let h = headers(v.get("payload").unwrap_or(&Value::Null));
    let from = parse_address(&decode_words(header(&h, "From"))).unwrap_or_default();
    MsgMeta {
        id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        from_name: from.name,
        from_email: from.email,
        to: decode_words(header(&h, "To")),
        date: date_of(v),
        labels: labels_of(v),
    }
}

/// A conversation from `threads.get?format=metadata`.
pub fn summary(v: &Value) -> Option<ThreadSummary> {
    let id = v.get("id")?.as_str()?.to_string();
    let msgs = v.get("messages")?.as_array()?;
    let mut subject = String::new();
    let mut attachment = false;
    for m in msgs {
        let h = headers(m.get("payload").unwrap_or(&Value::Null));
        if subject.is_empty() {
            subject = decode_words(header(&h, "Subject"));
        }
        let ct = header(&h, "Content-Type").to_ascii_lowercase();
        attachment |= ct.starts_with("multipart/mixed") || ct.starts_with("application/") || m.pointer("/payload/mimeType").and_then(|x| x.as_str()).is_some_and(|t| t == "multipart/mixed");
    }
    let snippet = msgs.iter().rev().find_map(|m| m.get("snippet").and_then(|s| s.as_str()).filter(|s| !s.is_empty())).unwrap_or("");
    Some(ThreadSummary {
        id,
        history_id: v.get("historyId").and_then(|h| h.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0),
        snippet: unescape(snippet),
        subject,
        messages: msgs.iter().map(meta).collect(),
        attachment,
    })
}

/// A full message (`format=full`): headers, the best text and HTML bodies, and attachments.
pub fn message(v: &Value) -> Message {
    let payload = v.get("payload").cloned().unwrap_or(Value::Null);
    let h = headers(&payload);
    let mut m = Message {
        id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        thread_id: v.get("threadId").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        labels: labels_of(v),
        from: parse_address(&decode_words(header(&h, "From"))).unwrap_or_default(),
        to: parse_addresses(header(&h, "To")),
        cc: parse_addresses(header(&h, "Cc")),
        bcc: parse_addresses(header(&h, "Bcc")),
        reply_to: parse_addresses(header(&h, "Reply-To")),
        subject: decode_words(header(&h, "Subject")),
        date: date_of(v),
        snippet: unescape(v.get("snippet").and_then(|s| s.as_str()).unwrap_or("")),
        message_id: header(&h, "Message-ID").trim().to_string(),
        references: header(&h, "References").trim().to_string(),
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
        m.one_click = links.iter().any(|l| l.starts_with("https://")) && header(&h, "List-Unsubscribe-Post").to_ascii_lowercase().contains("one-click");
    }
    let ret = header(&h, "Return-Path");
    if let Some(dom) = ret.trim_matches(|c| c == '<' || c == '>').split('@').nth(1) {
        m.mailed_by = dom.to_string();
    }
    walk(&payload, &mut m, false);
    m
}

fn walk(part: &Value, m: &mut Message, in_alternative: bool) {
    let mime = part.get("mimeType").and_then(|x| x.as_str()).unwrap_or("").to_ascii_lowercase();
    let h = headers(part);
    let filename = part.get("filename").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let body = part.get("body").cloned().unwrap_or(Value::Null);
    if let Some(parts) = part.get("parts").and_then(|p| p.as_array()) {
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
        if n.is_empty() { format!("attachment.{}", mime.split('/').nth(1).unwrap_or("bin")) } else { n }
    } else {
        decode_words(&filename)
    };
    let inline = content_id.is_some() && !disposition.starts_with("attachment") && mime.starts_with("image/");
    m.attachments.push(Attachment { id: att_id, filename: name, mime, size, content_id, inline, data: inline_data });
}

// ------------------------------------------------------------------ outgoing

fn needs_encoding(s: &str) -> bool {
    s.bytes().any(|b| !(0x20..0x7f).contains(&b))
}

fn enc_header(s: &str) -> String {
    if needs_encoding(s) {
        format!("=?UTF-8?B?{}?=", b64(s.as_bytes()))
    } else {
        s.to_string()
    }
}

fn enc_addresses(list: &str) -> String {
    parse_addresses(list)
        .iter()
        .map(|a| {
            if a.name.is_empty() {
                a.email.clone()
            } else if needs_encoding(&a.name) {
                format!("{} <{}>", enc_header(&a.name), a.email)
            } else {
                format!("\"{}\" <{}>", a.name.replace('"', "'"), a.email)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub struct Outgoing {
    pub from: Address,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    /// what the user typed
    pub body: String,
    /// its bold, links, lists…
    pub rich: crate::rich::Rich,
    /// quoted earlier message as HTML (replies and forwards), appended under the text
    pub quote_html: Option<String>,
    pub quote_text: Option<String>,
    pub in_reply_to: String,
    pub references: String,
    /// (file name, mime type, bytes)
    pub files: Vec<(String, String, Vec<u8>)>,
}

fn wrap76(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 76 * 2);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && i % 76 == 0 {
            out.push_str("\r\n");
        }
        out.push(c);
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
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "csv" => "text/csv",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// One typed line as HTML the way Gmail's composer writes it: extra spaces and tabs kept
/// (HTML would squeeze them into one), web addresses and email addresses made into links.
pub fn line_html(line: &str, at_start: bool) -> String {
    let esc = crate::html::escape;
    let mut out = String::new();
    let mut at_start = at_start;
    let mut rest = line;
    while !rest.is_empty() {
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
        let word = &rest[..end];
        rest = &rest[end..];
        // leave trailing punctuation outside the link ("see example.com." -> link + ".")
        let core = word.trim_end_matches(|c: char| ".,;:!?)]}'\"".contains(c));
        let tail = &word[core.len()..];
        let lower = core.to_ascii_lowercase();
        let href = if lower.starts_with("http://") || lower.starts_with("https://") {
            Some(core.to_string())
        } else if lower.starts_with("www.") && core.len() > 5 {
            Some(format!("http://{core}"))
        } else if let Some((user, host)) = core.split_once('@') {
            let ok = !user.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && !core.contains(['<', '>', '/', '(', ')']);
            ok.then(|| format!("mailto:{core}"))
        } else {
            None
        };
        match href {
            Some(h) if !core.is_empty() => {
                out.push_str(&format!("<a href=\"{}\">{}</a>{}", esc(&h), esc(core), esc(tail)));
            }
            _ => out.push_str(&esc(word)),
        }
    }
    out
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

/// Builds the RFC 5322 message Gmail's `messages.send` wants.
pub fn build(o: &Outgoing) -> Vec<u8> {
    let mut h = String::new();
    let from = if o.from.name.is_empty() { o.from.email.clone() } else { format!("{} <{}>", enc_header(&o.from.name), o.from.email) };
    h += &format!("From: {from}\r\n");
    if !o.to.trim().is_empty() {
        h += &format!("To: {}\r\n", enc_addresses(&o.to));
    }
    if !o.cc.trim().is_empty() {
        h += &format!("Cc: {}\r\n", enc_addresses(&o.cc));
    }
    if !o.bcc.trim().is_empty() {
        h += &format!("Bcc: {}\r\n", enc_addresses(&o.bcc));
    }
    h += &format!("Subject: {}\r\n", enc_header(&o.subject));
    if !o.in_reply_to.is_empty() {
        h += &format!("In-Reply-To: {}\r\n", o.in_reply_to);
    }
    if !o.references.is_empty() {
        h += &format!("References: {}\r\n", o.references);
    }
    h += &format!("Date: {}\r\n", chrono::Local::now().to_rfc2822());
    h += "MIME-Version: 1.0\r\n";

    let mut text = o.rich.plain(&o.body);
    if let Some(q) = &o.quote_text {
        text.push_str("\n\n");
        text.push_str(q);
    }
    let mut html = format!("<div dir=\"auto\">{}</div>", o.rich.html(&o.body));
    if let Some(q) = &o.quote_html {
        html.push_str("<br>");
        html.push_str(q);
    }
    let alt_b = boundary();
    let mut alt = String::new();
    alt += &format!("Content-Type: multipart/alternative; boundary=\"{alt_b}\"\r\n\r\n");
    alt += &format!("--{alt_b}\r\nContent-Type: text/plain; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", wrap76(&b64(text.replace('\n', "\r\n").as_bytes())));
    alt += &format!("--{alt_b}\r\nContent-Type: text/html; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", wrap76(&b64(html.as_bytes())));
    alt += &format!("--{alt_b}--\r\n");

    let mut out = h;
    if o.files.is_empty() {
        out += &alt;
    } else {
        let mix_b = boundary();
        out += &format!("Content-Type: multipart/mixed; boundary=\"{mix_b}\"\r\n\r\n");
        out += &format!("--{mix_b}\r\n{alt}");
        for (name, mime, data) in &o.files {
            let n = if needs_encoding(name) { format!("UTF-8''{}", crate::auth::enc(name)) } else { name.replace('"', "") };
            let star = if needs_encoding(name) { "*" } else { "" };
            let q = if star.is_empty() { "\"" } else { "" };
            out += &format!(
                "--{mix_b}\r\nContent-Type: {mime}; name{star}={q}{n}{q}\r\nContent-Disposition: attachment; filename{star}={q}{n}{q}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
                wrap76(&b64(data))
            );
        }
        out += &format!("--{mix_b}--\r\n");
    }
    out.into_bytes()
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
}
