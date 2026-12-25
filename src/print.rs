//! Printing: a page in the browser that opens its print window by itself. It's made on a thread
//! of its own, since pictures in the mails and the pages of a PDF have to be fetched or drawn.
//! "Show original" is such a page too.

use crate::app::App;
use crate::html::escape as esc;
use crate::mail::Ev;
use crate::model::*;
use base64::Engine;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// More pages of a PDF than this would be too much for the browser.
const PAGES: u32 = 300;

const STYLE: &str = "\
body{font-family:'Segoe UI',Arial,sans-serif;color:#202124;margin:24px 32px;font-size:14px}\
.top{display:flex;justify-content:space-between;align-items:center;border-bottom:2px solid #dadce0;padding-bottom:8px}\
.top b{font-size:20px;color:#ea4335} h1{font-size:20px;font-weight:600;margin:18px 0 2px}\
.count{color:#5f6368;font-size:12px;margin-bottom:10px}\
.msg{border-top:1px solid #dadce0;padding:14px 0;page-break-inside:auto}\
.head{display:flex;justify-content:space-between} .date{color:#5f6368;font-size:12px}\
.to{color:#5f6368;font-size:12px;margin:2px 0 12px} .files{color:#5f6368;font-size:12px;margin-top:10px}\
.react{font-size:13px;margin-top:8px} .text div{white-space:pre-wrap;min-height:1em} img{max-width:100%}";

/// A picture alone, or pages of which each takes a sheet.
const SHEETS: &str = "@page{margin:0} body{margin:0} img{display:block;margin:0 auto;max-width:100%;max-height:100vh;page-break-after:always} img:last-of-type{page-break-after:auto}";

/// "Original message".
const ORIGINAL: &str = "\
body{font-family:'Segoe UI',Arial,sans-serif;color:#202124;margin:24px 40px;font-size:14px}\
h1{font-size:22px;font-weight:400;margin:0 0 16px} table{border-collapse:collapse;width:100%;margin:0 0 20px}\
td{border:1px solid #dadce0;padding:10px 14px;vertical-align:top;overflow-wrap:anywhere} td:first-child{width:150px;color:#5f6368}\
button{font:500 14px 'Segoe UI',Arial,sans-serif;color:#0b57d0;background:none;border:1px solid #747775;border-radius:18px;padding:8px 18px;cursor:pointer;margin:0 0 16px}\
#raw{background:#f5f5f5;border:1px solid #dadce0;padding:16px;white-space:pre-wrap;overflow-wrap:anywhere;font:12px/1.45 Consolas,monospace;margin:0}";

/// Of a longer mail (one with big files) that page has only the start.
const RAW: usize = 2 * 1024 * 1024;

const PRINT: &str = "window.addEventListener('load',function(){window.print()})";
const COPY: &str = "\
document.getElementById('copy').addEventListener('click',function(){\
var r=document.createRange(),s=getSelection();r.selectNodeContents(document.getElementById('raw'));\
s.removeAllRanges();s.addRange(r);document.execCommand('copy');s.removeAllRanges();this.textContent='Copied'})";

/// What can be printed from the viewer.
pub enum File {
    Picture { bytes: Arc<Vec<u8>>, mime: String },
    Pdf { bytes: Arc<Vec<u8>>, password: String },
}

impl App {
    /// "Print all": the whole conversation.
    pub fn print(&mut self, thread: &str) {
        let me = self.acct().map(|a| Address { name: a.info.name.clone(), email: a.info.email.clone() });
        match (self.thread_now(thread).cloned(), me) {
            (Some(t), Some(me)) => self.print_thread(&t, &me),
            _ => {
                self.toast("Open the conversation to print it.", None);
            }
        }
    }

    /// "Print" of one message: of the open conversation, or of a mail in the viewer.
    pub fn print_message(&mut self, msg: &str) {
        let me = self.acct().map(|a| Address { name: a.info.name.clone(), email: a.info.email.clone() });
        let open = self.shown_now().filter(|t| t.messages.iter().any(|m| m.id == msg)).map(|t| (t.id.clone(), t.subject.clone()));
        let Some((m, me)) = self.message(msg).cloned().zip(me) else { return };
        let (id, subject) = open.unwrap_or_else(|| (String::new(), m.subject.clone()));
        self.print_thread(&Thread { messages: vec![m], id, subject, ..Default::default() }, &me);
    }

    pub fn print_thread(&mut self, t: &Thread, me: &Address) {
        let shown = t.messages.iter().filter(|m| !crate::more::hidden_reaction(t, m) && !m.has(DRAFT));
        let reacts = |m: &Message| self.reactions_for(&t.id, &m.message_id).iter().map(|(e, who, _)| format!("{e} {}", esc(&who.join(", ")))).collect::<Vec<_>>();
        // (what's quoted is printed only if it was brought out)
        let mut msgs: Vec<(Message, Vec<String>, bool)> = shown.map(|m| (m.clone(), reacts(m), self.bodies.get(&m.id).is_some_and(|b| b.out))).collect();
        // (the files of a message on its way are here)
        for (m, ..) in &mut msgs {
            for a in m.attachments.iter_mut().filter(|a| a.data.is_none()) {
                a.data = self.part_of(&m.id, &a.id).filter(|p| !p.data.is_empty()).map(|p| p.data.to_vec());
            }
        }
        let subject = if t.subject.trim().is_empty() { "(no subject)".to_string() } else { t.subject.clone() };
        let (remote, demo, me) = (msgs.iter().all(|m| self.shows_pictures(&m.0)), self.demo, me.clone());
        let api = self.acct().and_then(|a| a.api.clone());
        self.hub.must(move || {
            let n = msgs.len();
            let mut h = format!(
                "<div class=\"top\"><b>gmail-rs</b><span>{} &lt;{}&gt;</span></div><h1 dir=\"auto\">{}</h1><div class=\"count\">{n} message{}</div>",
                esc(&me.name),
                esc(&me.email),
                esc(&subject),
                if n == 1 { "" } else { "s" }
            );
            for (m, reacts, all) in &msgs {
                // the pictures inside of the text: only this message knows them
                let named = m.html.as_deref().map(crate::mime::cids).unwrap_or_default();
                let mut pics = HashMap::new();
                for a in m.attachments.iter().filter(|a| a.content_id.as_ref().is_some_and(|c| named.contains(c))) {
                    let bytes = match (&a.data, &api) {
                        (Some(d), _) => Some(d.clone()),
                        _ if demo => crate::demo::file(&a.filename),
                        (None, Some(api)) => api.attachment(&m.id, &a.id).ok(),
                        _ => None,
                    };
                    if let (Some(b), Some(c)) = (bytes, &a.content_id) {
                        pics.insert(c.clone(), data_url(&a.mime, &b));
                    }
                }
                h += &message_html(m, reacts, &pics, *all);
            }
            print_page(&subject, STYLE, &h, remote)
        });
    }

    /// "Show original": the message as it came, under what Gmail found out about its sender.
    pub fn show_original(&mut self, msg: &str) {
        let Some(m) = self.message(msg).cloned() else { return };
        let api = self.acct().and_then(|a| a.api.clone());
        let demo = self.demo;
        self.hub.must(move || {
            let raw = match api {
                _ if demo => Ok(crate::demo::raw(&m)),
                Some(api) => api.raw(&m.id),
                None => Err(crate::auth::REAUTH.to_string()),
            };
            match raw {
                Ok(r) => show(&format!("Original message {}", m.id), ORIGINAL, &original(&r, m.date), false, COPY, "Opened the original in your browser."),
                Err(e) => Ev::Note(format!("Couldn't get the original. {}", crate::sending::plain(&e))),
            }
        });
    }

    /// A file from the viewer.
    pub fn print_file(&mut self, name: &str, file: File) {
        let name = name.to_string();
        self.hub.must(move || match file {
            File::Picture { bytes, mime } => print_page(&name, SHEETS, &format!("<img src=\"{}\">", data_url(&mime, &bytes)), false),
            File::Pdf { bytes, password } => match crate::pdf::pages(&bytes, &password, 1700, PAGES) {
                Ok((pages, _)) => print_page(&name, SHEETS, &pages.iter().map(|p| format!("<img src=\"{}\">", data_url("image/png", p))).collect::<String>(), false),
                Err(_) => Ev::Note("This PDF can't be printed from here. Open it in another app.".into()),
            },
        });
    }
}

fn data_url(mime: &str, b: &[u8]) -> String {
    let mime = if mime.starts_with("image/") { mime } else { "image/png" };
    format!("data:{};base64,{}", esc(mime), base64::engine::general_purpose::STANDARD.encode(b))
}

/// Printed instead of the conversation so far, which is there already or was never asked for.
const HIDDEN: &str = "<div style=\"color:#505\">[Quoted text hidden]</div>";

/// A message as Gmail prints it: who, when, to whom, and the text (`all`: what's quoted as well).
fn message_html(m: &Message, reacts: &[String], pics: &HashMap<String, String>, all: bool) -> String {
    let names = |v: &[Address]| v.iter().map(|a| format!("<bdi>{}</bdi>", esc(&a.full()))).collect::<Vec<_>>().join(", ");
    let when = if m.date == 0 { String::new() } else { local(m.date).format("%a, %b %-d, %Y at %-I:%M %p").to_string() };
    let mut to = vec![format!("To: {}", names(&m.to))];
    to.extend([("Cc", &m.cc), ("Bcc", &m.bcc)].into_iter().filter(|x| !x.1.is_empty()).map(|(k, v)| format!("{k}: {}", names(v))));
    let mut h = format!(
        "<div class=\"msg\"><div class=\"head\"><span><b><bdi>{}</bdi></b> &lt;{}&gt;</span><span class=\"date\">{when}</span></div><div class=\"to\">{}</div>",
        esc(&m.from.display()),
        esc(&m.from.email),
        to.join("<br>"),
    );
    let sort = if all { crate::folds::Sort::Forward } else { crate::folds::of(m) };
    h += &match (&m.html, &m.text) {
        (Some(x), _) => format!("<div class=\"body\">{}</div>", with_pictures(&strip_unsafe(crate::html::without_quotes(x, sort, HIDDEN).as_ref().unwrap_or(x)), pics)),
        // (each line in the direction it's written in)
        (None, Some(x)) => {
            let lines: Vec<&str> = x.trim_end().lines().collect();
            let hidden = crate::folds::lines(&lines, sort).unwrap_or(0..0);
            let line = |(i, l): (usize, &&str)| match i {
                i if !hidden.contains(&i) => format!("<div dir=\"auto\">{}</div>", esc(l)),
                i if i == hidden.start => HIDDEN.to_string(),
                _ => String::new(),
            };
            format!("<div class=\"text\">{}</div>", lines.iter().enumerate().map(line).collect::<String>())
        }
        _ => String::new(),
    };
    if !reacts.is_empty() {
        h += &format!("<div class=\"react\">{}</div>", reacts.join(" &nbsp; "));
    }
    let files: Vec<String> = m.attachments.iter().filter(|a| !a.inline).map(|a| format!("<bdi>{}</bdi>", esc(&a.filename))).collect();
    if !files.is_empty() {
        h += &format!("<div class=\"files\">Attachments: {}</div>", files.join(", "));
    }
    h + "</div>"
}

/// Puts the pictures of a mail into its HTML, where it says `cid:…`.
fn with_pictures(html: &str, pics: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(p) = rest.find("cid:") {
        let after = &rest[p + 4..];
        let end = after.find(['"', '\'', ')', '>', '<', ' ', '\n', '\r', '&']).unwrap_or(after.len());
        let id = String::from_utf8_lossy(&crate::mime::percent_decode(&after[..end])).into_owned();
        out.push_str(&rest[..p]);
        match pics.get(&id) {
            Some(d) => out.push_str(d),
            None => out.push_str(&rest[p..p + 4 + end]),
        }
        rest = &after[end..];
    }
    out + rest
}

/// Mail HTML without what could act on its own in a browser page: scripts, frames, plug-ins,
/// redirects and <base>. (The page's Content-Security-Policy stops the rest.)
fn strip_unsafe(h: &str) -> String {
    let low = h.to_ascii_lowercase();
    let mut out = String::with_capacity(h.len());
    let mut i = 0;
    while i < h.len() {
        let rest = &low[i..];
        let tag = ["<script", "<meta", "<base", "<link", "<iframe", "<frame", "<object", "<embed"].into_iter().find(|t| rest.starts_with(t) && rest[t.len()..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric()));
        if let Some(t) = tag {
            let close = match t {
                "<script" => Some("</script"),
                "<iframe" => Some("</iframe"),
                "<object" => Some("</object"),
                _ => None,
            };
            let end = match close {
                Some(c) => rest.find(c).and_then(|k| rest[k..].find('>').map(|j| i + k + j + 1)),
                None => rest.find('>').map(|k| i + k + 1),
            };
            i = end.unwrap_or(h.len());
            continue;
        }
        let ch = h[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Where the pages are put.
pub fn folder() -> PathBuf {
    if cfg!(test) { crate::config::test_folder("print") } else { std::env::temp_dir().join("gmail-rs-print") }
}

/// What's in the page of "Show original". `came`: when Gmail got it.
fn original(raw: &[u8], came: i64) -> String {
    let m = crate::eml::read(raw);
    let mut rows = vec![("Message ID", m.message_id.clone())];
    if m.date != 0 {
        // (the clocks of two computers: "after -3 seconds" would say nothing)
        let took = (came - m.date) / 1000;
        let took = match took {
            1 => " (Delivered after 1 second)".to_string(),
            0..=119 => format!(" (Delivered after {took} seconds)"),
            120..=7199 => format!(" (Delivered after {} minutes)", took / 60),
            7200..=1_000_000 => format!(" (Delivered after {} hours)", took / 3600),
            _ => String::new(),
        };
        rows.push(("Created on:", local(m.date).format("%a, %b %-d, %Y at %-I:%M %p").to_string() + &took));
    }
    rows.push(("From:", m.from.full()));
    rows.push(("To:", m.to.iter().map(|a| a.full()).collect::<Vec<_>>().join(", ")));
    rows.push(("Subject:", m.subject.clone()));
    rows.extend(crate::mime::checks(&crate::eml::header(raw, "Authentication-Results")));
    let table: String = rows.iter().filter(|r| !r.1.is_empty()).map(|(k, v)| format!("<tr><td>{k}</td><td><bdi>{}</bdi></td></tr>", esc(v))).collect();
    let text = String::from_utf8_lossy(&raw[..raw.len().min(RAW)]);
    let rest = if raw.len() > RAW { format!("<p>That's the start of it, of {} in all. \"Download message\" in the message's menu gets everything.</p>", human_size(raw.len() as u64)) } else { String::new() };
    format!("<h1>Original message</h1><table>{table}</table><button id=\"copy\">Copy to clipboard</button><pre id=\"raw\" dir=\"ltr\">{}</pre>{rest}", esc(&text))
}

/// Opens a page in the browser that opens its print window. `remote`: whether its pictures may
/// come from the web.
fn print_page(title: &str, style: &str, body: &str, remote: bool) -> Ev {
    show(title, style, body, remote, PRINT, "Opened in your browser for printing.")
}

/// Opens a page in the browser. Nothing runs in it but this script; `note`: what to say then.
fn show(title: &str, style: &str, body: &str, remote: bool, script: &str, note: &str) -> Ev {
    let mut b = [0u8; 12];
    let _ = getrandom::fill(&mut b);
    let nonce: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let from = if remote { " https: http:" } else { "" };
    let page = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:{from}; style-src 'unsafe-inline'; font-src data:; script-src 'nonce-{nonce}'; base-uri 'none'; form-action 'none'\">\
         <title>{} - gmail-rs</title><style>{style}</style></head><body>{body}\
         <script nonce=\"{nonce}\">{script}</script></body></html>",
        esc(title)
    );
    let _ = std::fs::create_dir_all(folder());
    let path = folder().join(format!("{}.html", crate::sys::safe_name(&title.chars().take(80).collect::<String>())));
    match std::fs::write(&path, page) {
        Ok(()) => {
            crate::sys::launch(&path);
            Ev::Note(note.into())
        }
        Err(e) => Ev::Note(format!("Couldn't make the page for the browser: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_what_could_run() {
        let h = "<p>Hi</p><SCRIPT>alert(1)</script><meta http-equiv=refresh content=0><iframe src=x></iframe><b>ok</b><metadata>";
        assert_eq!(strip_unsafe(h), "<p>Hi</p><b>ok</b><metadata>");
    }

    #[test]
    fn the_original() {
        let raw = "Delivered-To: me@x.com\r\nReceived: by mx.google.com\r\nAuthentication-Results: mx.google.com;\r\n       dkim=fail header.i=@list.com;\r\n       dkim=pass header.i=@news.shop.com header.s=s1;\r\n       spf=pass (google.com: domain of a@b.shop.com designates 2a00:1450::33 as permitted sender) smtp.mailfrom=a@b.shop.com;\r\n       dmarc=pass (p=REJECT) header.from=shop.com\r\nAuthentication-Results: mx.google.com; spf=fail\r\nDate: Thu, 24 Dec 2026 10:00:00 +0000\r\nMessage-ID: <1@shop.com>\r\nFrom: =?UTF-8?B?16nXnNeV150=?= <a@shop.com>\r\nTo: me@x.com\r\nSubject: 1 < 2\r\n\r\n<script>alert(1)</script>\r\n";
        let sent = chrono::DateTime::parse_from_rfc3339("2026-12-24T10:00:00Z").unwrap().timestamp_millis();
        let h = original(raw.as_bytes(), sent + 1500);
        for want in ["<td>Message ID</td><td><bdi>&lt;1@shop.com&gt;</bdi></td>", "(Delivered after 1 second)</bdi>", "<td>From:</td><td><bdi>שלום &lt;a@shop.com&gt;</bdi></td>", "<td>Subject:</td><td><bdi>1 &lt; 2</bdi></td>", "<td>SPF</td><td><bdi>PASS with IP 2a00:1450::33</bdi></td>", "<td>DKIM</td><td><bdi>'PASS' with domain news.shop.com</bdi></td>", "<td>DMARC</td><td><bdi>'PASS'</bdi></td>", "&lt;script&gt;alert(1)&lt;/script&gt;"] {
            assert!(h.contains(want), "{want}\n{h}");
        }
        assert!(!h.contains("<script"));
        assert!(original(raw.as_bytes(), sent + 200_000).contains("(Delivered after 3 minutes)"));
        assert!(!original(raw.as_bytes(), sent - 5000).contains("Delivered after"));
        // a sender can write such a header too: only Gmail's own counts
        assert!(!original(b"Authentication-Results: mx.evil.com; spf=pass\r\nSubject: x\r\n\r\nHi", 0).contains("SPF"));
        // a big one: only its start
        let big = [b"Subject: x\r\n\r\n".to_vec(), vec![b'a'; 3 * 1024 * 1024]].concat();
        let h = original(&big, 0);
        assert!(h.len() < RAW + 5000 && h.contains("of 3.0 MB in all"), "{}", &h[h.len() - 300..]);
    }

    #[test]
    fn a_message_with_its_pictures() {
        let pics = HashMap::from([("a b@x".to_string(), "data:image/png;base64,QQ==".to_string())]);
        assert_eq!(with_pictures("<img src=\"cid:a%20b@x\"><img src='cid:other'>cid:", &pics), "<img src=\"data:image/png;base64,QQ==\"><img src='cid:other'>cid:");
        let m = Message { from: Address { name: "דנה <b>".into(), email: "d@x.com".into() }, to: crate::mime::parse_addresses("a@x.com, b@x.com"), text: Some("שלום\n1 < 2\n".into()), attachments: vec![Attachment { filename: "a&b.pdf".into(), ..Default::default() }], ..Default::default() };
        let h = message_html(&m, &["👍 You".into()], &pics, false);
        for want in ["<bdi>דנה &lt;b&gt;</bdi></b> &lt;d@x.com&gt;", "To: <bdi>a@x.com</bdi>, <bdi>b@x.com</bdi></div>", "<div dir=\"auto\">שלום</div><div dir=\"auto\">1 &lt; 2</div></div>", "👍 You", "Attachments: <bdi>a&amp;b.pdf</bdi>"] {
            assert!(h.contains(want), "{want}\n{h}");
        }
    }

    #[test]
    fn quotes_are_left_out() {
        let quote = "<div class=gmail_quote>On Mon, 21 Dec 2026, Dana wrote:<blockquote class=gmail_quote>Lunch?</blockquote></div>";
        let html = Message { html: Some(format!("<style>p{{color:red}}</style><p>Yes.</p>{quote}<p>Bye</p>")), ..Default::default() };
        let text = Message { text: Some("Yes.\nOn Mon, 21 Dec 2026, Dana wrote:\n> Lunch?\n> Dana".into()), ..Default::default() };
        let none = HashMap::new();
        let h = message_html(&html, &[], &none, false);
        assert!(h.contains(&format!("<p style=\"color:red\">Yes.</p>{HIDDEN}<p style=\"color:red\">Bye</p>")) && !h.contains("Lunch?") && !h.contains("Dana wrote"), "{h}");
        assert!(message_html(&html, &[], &none, true).contains(quote));
        let h = message_html(&text, &[], &none, false);
        assert!(h.ends_with(&format!("<div dir=\"auto\">Yes.</div>{HIDDEN}</div></div>")), "{h}");
        assert!(message_html(&text, &[], &none, true).contains("&gt; Lunch?"));
    }
}
