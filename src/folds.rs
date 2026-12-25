//! What of a mail is the conversation so far, which hides behind "•••" ("trimmed content"). An
//! answer never does: one that's written under what it answers stays in sight, and between quoted
//! lines nothing is hidden but what comes after the last answer. A forwarded mail is shown whole.

use crate::html::{El, Node};
use std::collections::HashSet;
use std::ops::Range;

/// What a mail is to the one it may have in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    New,
    Answer,
    Forward,
}

/// What there is to see, piece by piece: a text between two tags, a picture, a line across.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Own,
    Quoted,
    /// a line across, which goes with the quote under it
    Rule,
    /// Under a quote, and nobody misses it: a signature, the small print of a mailing list, a
    /// picture that counts readers.
    Little,
}

struct Piece<'a> {
    kind: Kind,
    /// what stands in one line has the same number
    line: usize,
    text: &'a str,
}

/// How mail programs in many languages begin the line above a forwarded mail …
const FORWARDED: &[&str] = &[
    "forward", "weitergeleitet", "reenviad", "transfér", "transmis", "réexpédi", "inoltrat", "encaminhad", "doorgestuurd", "vidarebefordra", "videresend", "videresendt", "välitetty", "przekazan", "przesłan", "переслан", "переадрес", "пересыл", "הועבר", "מועבר", "yönlendir", "iletilen", "přeposlan", "továbbított",
    "转发", "轉寄", "转寄", "転送", "전달", "إعادة توجيه", "معاد توجيه", "محولة",
];
/// … without dashes around it (Apple's do) …
const BEGIN: &[&str] = &["begin forwarded message", "anfang der weitergeleiteten", "début du message", "inicio del mensaje reenviado", "inizio messaggio inoltrato", "início da mensagem", "begin doorgestuurd bericht", "начало переадресованного", "начало пересылаемого", "תחילת ההודעה"];
/// … and the one above a mail that's answered.
const ORIGINAL: &[&str] = &[
    "original message", "original appointment", "ursprüngliche nachricht", "originalnachricht", "message d'origine", "message d’origine", "message original", "mensaje original", "messaggio originale", "mensagem original", "oorspronkelijk bericht", "הודעה מקורית", "исходное сообщение", "opprinnelig melding", "oprindelig meddelelse",
    "ursprungligt meddelande", "oryginalna wiadomość", "wiadomość oryginalna", "původní zpráva", "eredeti üzenet", "orijinal mesaj", "原始邮件", "原始郵件", "元のメッセージ", "원본 메시지", "الرسالة الأصلية",
];
/// "On Monday Dana wrote:"
const WROTE: &[&str] = &["wrote", "schrieb", "écrit", "escribió", "escribio", "ha scritto", "escreveu", "schreef", "skrev", "napisał", "napsal", "kirjoitti", "írta", "написал", "пише", "писал", "yazdı", "כתב", "מאת", "كتب", "写道", "寫道", "のメール", "書き", "작성", "έγραψε", "a scris"];
/// "Sent from my phone", at the end.
const SENT_FROM: &[&str] = &["sent from my", "sent from mail for", "sent from outlook", "sent from yahoo", "sent from proton", "sent with", "get outlook for", "von meinem", "gesendet mit", "envoyé de mon", "envoyé à partir de", "enviado desde", "enviado do meu", "inviato da", "verzonden vanaf", "отправлено с", "נשלח מה", "נשלח מא"];
/// The head of the older mail as Outlook writes it: "From: … Sent: … To: … Subject: …".
const FROM: &[&str] = &["from", "von", "de", "da", "van", "fra", "från", "מאת", "от", "od", "kimden", "feladó", "lähettäjä", "差出人", "发件人", "寄件者", "보낸 사람", "من"];
const MORE: &[&str] = &[
    "sent", "date", "to", "cc", "subject", "gesendet", "datum", "an", "betreff", "envoyé", "envoyé le", "à", "objet", "enviado", "enviado el", "enviada em", "enviado em", "fecha", "para", "asunto", "assunto", "inviato", "data", "a", "oggetto", "verzonden", "aan", "onderwerp", "sendt", "til", "emne", "skickat", "till", "ämne", "נשלח", "תאריך", "אל", "עותק", "נושא",
    "отправлено", "дата", "кому", "копия", "тема", "wysłano", "do", "temat", "gönderme tarihi", "kime", "konu", "送信日時", "宛先", "件名", "发送时间", "收件人", "主题", "傳送時間", "收件者", "主旨", "보낸 날짜", "받는 사람", "제목",
];

/// A mail by its subject ("Re: …", "WG: …"), or by whether it says what it answers.
pub fn sort(subject: &str, answers: bool) -> Sort {
    let head: String = subject.trim_start().to_lowercase().chars().take(12).collect();
    let head = head.split([':', '：']).next().filter(|h| h.len() < head.len()).unwrap_or("").trim();
    let head = head.split('[').next().unwrap_or("");
    if ["fwd", "fw", "wg", "tr", "rv", "enc", "i", "vl", "vs", "vb", "doorst", "pd", "továbbítás", "ilt", "הועבר", "הע", "转发", "轉寄", "転送"].contains(&head) {
        Sort::Forward
    } else if answers || ["re", "aw", "sv", "antw", "odp", "ynt", "res", "rif", "ref", "vá", "השב", "תשובה", "回复", "回覆", "答复", "返信"].contains(&head) {
        Sort::Answer
    } else {
        Sort::New
    }
}

pub fn of(m: &crate::model::Message) -> Sort {
    sort(&m.subject, !m.in_reply_to.is_empty() || !m.references.is_empty())
}

fn blank_char(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{a0}' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

fn blank(s: &str) -> bool {
    s.chars().all(blank_char)
}

fn clean(s: &str) -> &str {
    s.trim_matches(blank_char)
}

fn has(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

/// "---------- Forwarded message ---------"
pub fn forwarded(s: &str) -> bool {
    let s = clean(s);
    if s.len() > 200 {
        return false;
    }
    let l = s.to_lowercase();
    s.starts_with("---") && has(&l, FORWARDED) || BEGIN.iter().any(|b| l.starts_with(b))
}

/// "-----Original Message-----"
fn original(s: &str) -> bool {
    let s = clean(s);
    s.len() < 200 && s.starts_with("---") && s.ends_with("---") && has(&s.to_lowercase(), ORIGINAL)
}

/// "On Mon, 21 Dec 2026 at 10:00, Dana <dana@x.com> wrote:"
fn wrote(s: &str) -> bool {
    let s = clean(s);
    if s.len() > 500 {
        return false;
    }
    let l = s.to_lowercase();
    if s.starts_with("---") && s.ends_with("---") {
        return has(&l, WROTE);
    }
    let day = s.contains(|c: char| c.is_ascii_digit());
    s.ends_with([':', '：']) && (day || s.contains('@')) && (has(&l, WROTE) || day && s.contains('@'))
}

/// The first of the two lines that such a one was broken into.
fn wrote_begins(s: &str) -> bool {
    let s = clean(s);
    let l = s.to_lowercase();
    s.len() < 200 && s.contains(|c: char| c.is_ascii_digit()) && !s.ends_with(['.', '!', '?', ':']) && ["on ", "am ", "le ", "el ", "il ", "em ", "op ", "den ", "dne ", "w dniu", "בתאריך", "ביום", "в ", "pe ", "2"].iter().any(|b| l.starts_with(b))
}

/// "Subject" of "Subject: Lunch".
fn label(s: &str) -> Option<String> {
    let s = clean(s).trim_start_matches(['*', '>', ' ']);
    let (l, _) = s.split_once([':', '：'])?;
    let l = clean(l).trim_end_matches('*');
    (l.chars().count() < 20).then(|| clean(l).to_lowercase())
}

/// The end of what somebody wrote: what's under it is a signature or small print.
fn ends(s: &str) -> bool {
    matches!(clean(s), "--" | "—") || s.trim_end().len() >= 8 && clean(s).chars().all(|c| c == '_')
}

/// The pieces that are hidden: up to the last one if there's nobody's answer after them.
fn choose(kinds: &[Kind]) -> Option<(usize, Option<usize>)> {
    use Kind::*;
    let first = kinds.iter().position(|k| *k == Quoted)?;
    // (the line across goes with what's under it)
    let above = |mut i: usize| {
        while i > 0 && kinds[i - 1] == Rule {
            i -= 1;
        }
        i
    };
    let Some(own) = kinds.iter().rposition(|k| *k == Own).filter(|o| *o > first) else {
        return Some((above(first), None));
    };
    if let Some(n) = kinds[own..].iter().position(|k| *k == Quoted) {
        return Some((above(own + n), None));
    }
    let last = kinds.iter().rposition(|k| *k == Quoted)?;
    kinds[first..last].iter().all(|k| *k != Own).then(|| (above(first), Some(last + 1)))
}

/// Finds the lines above quotes that belong to them, and the older mail that only its head tells.
fn heads(pieces: &mut [Piece], sort: Sort) {
    // which pieces are in each line
    let mut lines: Vec<Range<usize>> = vec![];
    for i in 0..pieces.len() {
        match lines.last_mut() {
            Some(l) if pieces[l.start].line == pieces[i].line => l.end = i + 1,
            _ => lines.push(i..i + 1),
        }
    }
    let text = |pieces: &[Piece], l: &Range<usize>| pieces[l.clone()].iter().map(|p| p.text).collect::<String>();
    if sort == Sort::Answer {
        let found = (0..lines.len()).find(|&n| {
            pieces[lines[n].start].kind == Kind::Own && label(&text(pieces, &lines[n])).is_some_and(|l| FROM.contains(&l.as_str())) && {
                let next = lines[n + 1..].iter().take(9).filter_map(|l| label(&text(pieces, l)));
                next.filter(|l| MORE.contains(&l.as_str())).count() >= 2
            }
        });
        if let Some(n) = found {
            // (a line of "_____" goes with it)
            let n = if n > 0 && ends(&text(pieces, &lines[n - 1])) { n - 1 } else { n };
            pieces[lines[n].start..].iter_mut().for_each(|p| p.kind = Kind::Quoted);
        }
    }
    for n in 1..lines.len() {
        if pieces[lines[n].start].kind != Kind::Quoted || pieces[lines[n - 1].start].kind != Kind::Own {
            continue;
        }
        // written in one line, or broken into two or three
        for more in 1..=3.min(n) {
            let all: String = lines[n - more..n].iter().map(|l| text(pieces, l) + " ").collect();
            if wrote(&all) && (more == 1 || wrote_begins(&text(pieces, &lines[n - more]))) {
                pieces[lines[n - more].start..lines[n].start].iter_mut().for_each(|p| p.kind = Kind::Quoted);
                if wrote_begins(&all) {
                    break;
                }
            }
        }
    }
}

// ------------------------------------------------------------------ mails with looks

/// What the mail programs put a quote in, together with the line above it.
pub fn around(e: &El) -> bool {
    ["gmail_quote", "gmail_extra", "yahoo_quoted", "protonmail_quote", "tutanota_quote", "zmail_extra"].iter().any(|c| e.has_class(c)) || matches!(e.attr("name"), Some("messageReplySection" | "quote")) || e.attr("id") == Some("mail-editor-reference-message-container")
}

/// A quote and nothing else.
pub fn quote(e: &El) -> bool {
    e.tag == "blockquote" && (around(e) || e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("cite"))) || e.has_class("moz-cite-prefix")
}

/// From here on all of it is the older mail: Outlook doesn't say where that ends.
fn begins(e: &El) -> bool {
    matches!(e.attr("id"), Some("appendonsend" | "divRplyFwdMsg"))
}

fn signature(e: &El) -> bool {
    e.has_class("gmail_signature") || e.has_class("moz-signature")
}

fn unseen(e: &El) -> bool {
    crate::render::SKIP.contains(&e.tag.as_str()) || e.attr("hidden").is_some() || e.attr("style").is_some_and(|s| s.contains("none") && crate::html::parse_decls(s).iter().any(|d| d.name == "display" && d.value.eq_ignore_ascii_case("none")))
}

/// What there is to see of an element by itself, without what's in it.
fn seen(e: &El) -> bool {
    e.tag == "hr" || e.tag == "img"
}

struct Walk<'a> {
    pieces: Vec<Piece<'a>>,
    line: usize,
    /// a forwarded mail has begun: from here on nothing is hidden
    whole: bool,
    /// all that comes is the older mail
    rest: bool,
    /// in the box around a quote, above the quote itself
    head: bool,
    /// something is quoted already
    any: bool,
    /// under "--"
    signed: bool,
}

impl<'a> Walk<'a> {
    fn add(&mut self, kind: Kind, text: &'a str) {
        self.any |= kind == Kind::Quoted;
        self.pieces.push(Piece { kind, line: self.line, text });
    }

    fn kids(&mut self, e: &'a El, quoted: bool) {
        for k in &e.kids {
            match k {
                Node::Text(t) if blank(t) => {}
                Node::Text(t) => self.text(t, quoted),
                Node::El(e) if unseen(e) => {}
                Node::El(e) => self.el(e, quoted),
            }
        }
    }

    fn text(&mut self, t: &'a str, quoted: bool) {
        let begins = self.pieces.last().is_none_or(|p| p.line != self.line);
        let kind = if self.whole {
            Kind::Own
        } else if quoted || self.rest {
            Kind::Quoted
        } else if begins && forwarded(t) {
            self.whole = true;
            Kind::Own
        } else if self.head {
            Kind::Quoted
        } else if begins && original(t) {
            self.rest = true;
            Kind::Quoted
        } else if self.any && (self.signed || begins && ends(t)) {
            self.signed = true;
            Kind::Little
        } else if self.any && begins && SENT_FROM.iter().any(|s| clean(t).to_lowercase().starts_with(s)) {
            Kind::Little
        } else {
            Kind::Own
        };
        self.add(kind, t);
    }

    fn el(&mut self, e: &'a El, quoted: bool) {
        let block = crate::render::BLOCK_TAGS.contains(&e.tag.as_str()) || matches!(e.tag.as_str(), "table" | "tr" | "td" | "th" | "caption" | "hr" | "br");
        self.line += usize::from(block);
        if seen(e) {
            // (one from the web may only be there to be counted; one that was put in is part of the answer)
            let own = e.tag == "img" && e.attr("src").is_some_and(|s| s.starts_with("cid:") || s.starts_with("data:"));
            let kind = match e.tag.as_str() {
                _ if self.whole => Kind::Own,
                _ if quoted || self.rest || self.head => Kind::Quoted,
                "hr" => Kind::Rule,
                _ if own && !self.signed || !self.any => Kind::Own,
                _ => Kind::Little,
            };
            self.add(kind, "");
        } else if quoted || self.rest || self.whole {
            self.kids(e, quoted);
        } else if first(e).is_some_and(forwarded) && (around(e) || quote(e)) {
            self.whole = true;
            self.kids(e, false);
        } else if quote(e) || e.tag == "blockquote" && self.told() {
            self.kids(e, true);
            self.head = false;
        } else if around(e) {
            if inner(e) {
                // the line above the quote, the quote, and maybe an answer under it
                let before = std::mem::replace(&mut self.head, true);
                self.kids(e, false);
                self.head &= before;
            } else {
                self.kids(e, true);
                self.head = false;
            }
        } else if begins(e) {
            self.rest = true;
            self.kids(e, true);
        } else if self.any && !self.head && signature(e) {
            let before = std::mem::replace(&mut self.signed, true);
            self.kids(e, false);
            self.signed = before;
        } else {
            self.kids(e, false);
        }
        self.line += usize::from(block);
    }

    /// Whether the last line there is says that somebody wrote what comes now.
    fn told(&self) -> bool {
        let Some(last) = self.pieces.last() else { return false };
        let n = self.pieces.iter().rev().take_while(|p| p.line == last.line).count();
        wrote(&self.pieces[self.pieces.len() - n..].iter().map(|p| p.text).collect::<String>())
    }
}

/// The first words in an element.
fn first(e: &El) -> Option<&str> {
    e.kids.iter().find_map(|k| match k {
        Node::Text(t) => (!blank(t)).then_some(t.as_str()),
        Node::El(e) if unseen(e) => None,
        Node::El(e) => first(e),
    })
}

/// Whether there's a quote in it.
pub fn inner(e: &El) -> bool {
    e.kids.iter().any(|k| matches!(k, Node::El(e) if quote(e) && e.tag == "blockquote" || inner(e)))
}

/// How many pieces there are to see in a node: as many as `Walk` finds.
fn count(n: &Node) -> usize {
    match n {
        Node::Text(t) => usize::from(!blank(t)),
        Node::El(e) if unseen(e) => 0,
        Node::El(e) if seen(e) => 1,
        Node::El(e) => e.kids.iter().map(count).sum(),
    }
}

/// What can't be taken out of what it's in, only emptied.
fn part(n: &Node, flex: bool) -> bool {
    matches!(n, Node::El(e) if flex || matches!(e.tag.as_str(), "body" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "caption" | "col"))
}

/// Finds the nodes that are hidden: the outermost ones with nothing else to see in them.
fn hide(e: &El, mut at: usize, from: usize, to: Option<usize>, out: &mut HashSet<usize>) {
    let flex = e.attr("style").is_some_and(|s| s.contains("flex") || s.contains("grid"));
    for k in &e.kids {
        let end = at + count(k);
        let before = |i: usize| to.is_none_or(|t| i < t);
        // (what has nothing to see goes when it's between hidden things)
        let all = if at == end { at > from && before(at) } else { at >= from && to.is_none_or(|t| end <= t) };
        if all && !part(k, flex) {
            out.insert(key(k));
        } else if let Node::El(e) = k {
            if end > from && before(at) && at != end {
                hide(e, at, from, to, out);
            }
        }
        at = end;
    }
}

/// How a node is called in the set of the hidden ones.
pub fn key(n: &Node) -> usize {
    n as *const Node as usize
}

/// The nodes of a mail that hide behind "•••" (see `key`).
pub fn nodes(root: &El, sort: Sort) -> HashSet<usize> {
    let mut out = HashSet::new();
    if sort == Sort::Forward {
        return out;
    }
    let mut w = Walk { pieces: vec![], line: 0, whole: false, rest: false, head: false, any: false, signed: false };
    w.kids(root, false);
    if !w.whole {
        heads(&mut w.pieces, sort);
    }
    if let Some((from, to)) = choose(&w.pieces.iter().map(|p| p.kind).collect::<Vec<_>>()) {
        hide(root, 0, from, to, &mut out);
    }
    out
}

/// Whether something is written under a quote in it, or between two.
pub fn answered(html: &str) -> bool {
    let doc = crate::html::parse(html);
    let mut w = Walk { pieces: vec![], line: 0, whole: false, rest: false, head: false, any: false, signed: false };
    w.kids(&doc.root, false);
    w.pieces.iter().skip_while(|p| p.kind != Kind::Quoted).any(|p| p.kind == Kind::Own)
}

// ------------------------------------------------------------------ plain text

/// The lines of a plain mail that hide behind "•••".
pub fn lines(all: &[&str], sort: Sort) -> Option<Range<usize>> {
    if sort == Sort::Forward {
        return None;
    }
    let (mut whole, mut rest, mut any, mut signed) = (false, false, false, false);
    let mut pieces = vec![];
    for (i, l) in all.iter().enumerate().filter(|(_, l)| !blank(l)) {
        let quoted = l.starts_with('>');
        whole |= !quoted && !rest && forwarded(l);
        rest |= !quoted && !whole && original(l);
        let kind = if whole {
            Kind::Own
        } else if quoted || rest {
            any = true;
            Kind::Quoted
        } else if any && (signed || ends(l)) {
            signed = true;
            Kind::Little
        } else if any && SENT_FROM.iter().any(|s| clean(l).to_lowercase().starts_with(s)) {
            Kind::Little
        } else {
            Kind::Own
        };
        pieces.push(Piece { kind, line: i, text: l });
    }
    if !whole {
        heads(&mut pieces, sort);
    }
    let (from, to) = choose(&pieces.iter().map(|p| p.kind).collect::<Vec<_>>())?;
    Some(pieces[from].line..to.map_or(all.len(), |t| pieces[t - 1].line + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_mails_are() {
        for (s, sort) in [
            ("Lunch", Sort::New),
            ("Re: Lunch", Sort::Answer),
            ("RE : Lunch", Sort::Answer),
            ("Re[2]: Lunch", Sort::Answer),
            ("AW: WG: Essen", Sort::Answer),
            ("Fwd: Re: Lunch", Sort::Forward),
            ("WG: Essen", Sort::Forward),
            ("הועבר: ארוחה", Sort::Forward),
            ("השב: ארוחה", Sort::Answer),
            ("Reports: all of them", Sort::New),
            ("Tomorrow at 10: lunch", Sort::New),
            ("", Sort::New),
        ] {
            assert_eq!(super::sort(s, false), sort, "{s}");
        }
        assert_eq!(super::sort("Lunch", true), Sort::Answer);
    }

    #[test]
    fn lines_above_quotes() {
        for s in ["On Mon, 21 Dec 2026 at 10:00, Dana <dana@x.com> wrote:", "Am 21.12.26 um 10:00 schrieb Dana:", "\u{202b}בתאריך יום ב׳, 21 בדצמ׳ 2026 ב-10:00 מאת \u{202a}Dana\u{202c}\u{200f} <\u{202a}dana@x.com\u{202c}\u{200f}>:\u{202c}", "21.12.2026, 10:00, \"Dana\" <dana@x.com>:", "---- On Mon, 21 Dec 2026 10:00:00 +0200 Dana <dana@x.com> wrote ----"] {
            assert!(wrote(s), "{s}");
        }
        for s in ["Here's the list:", "I wrote it down.", "Call me at 10:", "Dana wrote", ""] {
            assert!(!wrote(s), "{s}");
        }
        assert!(forwarded("---------- Forwarded message ---------") && forwarded("Begin forwarded message:") && forwarded("-------- Weitergeleitete Nachricht --------"));
        assert!(!forwarded("I forwarded it to Dana:") && !forwarded("-----Original Message-----") && !forwarded("--- the plan ---"));
        assert!(original("-----Original Message-----") && original("-------- הודעה מקורית --------") && !original("The original message is gone"));
    }

    /// The text that stays, "|" where something is hidden, and how much of it there is.
    fn html(h: &str, sort: Sort) -> String {
        fn go(e: &El, hidden: &HashSet<usize>, out: &mut String) {
            for k in &e.kids {
                match k {
                    k if hidden.contains(&key(k)) => {
                        if !out.ends_with('|') {
                            out.push('|');
                        }
                    }
                    Node::Text(t) => out.push_str(t),
                    Node::El(e) => go(e, hidden, out),
                }
            }
        }
        let d = crate::html::parse(h);
        let mut out = String::new();
        go(&d.root, &nodes(&d.root, sort), &mut out);
        out.split_whitespace().collect::<Vec<_>>().join(" ").replace(" |", "|")
    }

    const HEAD: &str = "<div dir=ltr class=gmail_attr>On Mon, 21 Dec 2026 at 10:00, Dana &lt;<a href='mailto:dana@x.com'>dana@x.com</a>&gt; wrote:<br></div>";

    #[test]
    fn answers_stay_in_sight() {
        let q = |s: &str| format!("<blockquote class=gmail_quote>{s}</blockquote>");
        // above the quote, as nearly all of them
        let top = format!("<div dir=ltr>Yes.</div><br><div class='gmail_quote gmail_quote_container'>{HEAD}{}</div>", q("<div>Lunch?</div>"));
        assert_eq!(html(&top, Sort::Answer), "Yes.|");
        // Gmail's own signature stands under the quote, and so do a list's small print and what a phone adds
        for under in ["<br clear=all><br>-- <br><div dir=ltr class=gmail_signature>Dana<br>Lead</div>", "<div class=gmail_signature>Dana</div>", "<p></p>\n\n-- <br />\nYou got this because you are on the list.<br />To leave it, write to us.", "_______________________________________________<br>The list<br>list@x.com", "<div>Sent from my iPhone</div>", "<img src='https://count.example/1.gif' width=1 height=1>"] {
            assert_eq!(html(&format!("{top}{under}"), Sort::Answer), "Yes.|", "{under}");
        }
        // under it: only the quote is hidden
        assert_eq!(html(&format!("{top}<div>The office's line at the end of all mails</div>"), Sort::Answer), "Yes.|The office's line at the end of all mails");
        let gmail = format!("<div class=gmail_quote>{HEAD}{}<div><br></div><div>My answer</div><div>-- <br>Ron</div></div>", q("Lunch?"));
        assert_eq!(html(&gmail, Sort::Answer), "|My answer-- Ron");
        let bird = "<div class='moz-cite-prefix'>Am 21.12.26 um 10:00 schrieb Dana:<br></div>\n<blockquote type='cite' cite='mid:1@x.com'><p>Lunch?</p></blockquote>\n<p>My answer</p>";
        assert_eq!(html(bird, Sort::Answer), "| My answer");
        // with an answer that's only a picture
        assert_eq!(html(&format!("<p>x</p><div class=gmail_quote>{HEAD}{}</div><img src='cid:1'>", q("Lunch?")), Sort::Answer), "x|");
        assert_eq!(nodes(&crate::html::parse(&format!("<p>x</p><div class=gmail_quote>{HEAD}{}</div><br><img src='cid:1'>", q("Lunch?"))).root, Sort::Answer).len(), 1);
        // between its lines: all of it can be read, but for what comes after the last answer
        let between = format!("<div class=gmail_quote>{HEAD}{}<div>At eight.</div>{}<div>The usual place.</div>", q("When?"), q("Where?"));
        assert_eq!(html(&format!("{between}</div>"), Sort::Answer), "On Mon, 21 Dec 2026 at 10:00, Dana <dana@x.com> wrote:When?At eight.Where?The usual place.");
        assert_eq!(html(&format!("{between}{}</div>", q("Bye<br>Dana")), Sort::Answer), "On Mon, 21 Dec 2026 at 10:00, Dana <dana@x.com> wrote:When?At eight.Where?The usual place.|");
        // nothing but a quote
        assert_eq!(html(&format!("<div dir=ltr><br></div><div class=gmail_quote>{HEAD}{}</div>", q("Lunch?")), Sort::Answer), "|");
    }

    #[test]
    fn quotes_of_other_programs() {
        // Apple's, whose "On … wrote:" is in the quote, and one that has it above
        assert_eq!(html("Yes.<div><br><blockquote type=\"cite\"><div>On 21 Dec 2026, at 10:00, Dana &lt;dana@x.com&gt; wrote:</div><br><div>Lunch?</div></blockquote></div><br>", Sort::Answer), "Yes.|");
        assert_eq!(html("<div>Yes.<br></div><div>On Mon, 21 Dec 2026, at 10:00, Dana wrote:<br></div><blockquote type=cite id=qt>Lunch?</blockquote>", Sort::Answer), "Yes.|");
        // broken into two lines
        assert_eq!(html("<p>Yes.</p>On Mon, 21 Dec 2026, at 10:00, Dana<br>&lt;dana@x.com&gt; wrote:<blockquote type=cite>Lunch?</blockquote>", Sort::Answer), "Yes.|");
        // a quote that only the line above it tells; any other indented text is part of the mail
        assert_eq!(html("<div>Yes.</div><div>21.12.2026, 10:00, \"Dana\" &lt;dana@x.com&gt;:</div><blockquote>Lunch?</blockquote>", Sort::Answer), "Yes.|");
        assert_eq!(html("<div>The rules:</div><blockquote>Be kind.</blockquote><div>Bye</div>", Sort::Answer), "The rules:Be kind.Bye");
        // Outlook's: the web one's, the phone's and Word's, with the line across
        for h in [
            "<div>Yes.</div><div id=appendonsend></div><hr style='display:inline-block;width:98%' tabindex=-1><div id=divRplyFwdMsg dir=ltr><b>From:</b> Dana<br><b>Sent:</b> Monday<br><b>To:</b> Ron<br><b>Subject:</b> Lunch<div>&nbsp;</div></div><div>Lunch?</div>",
            "<div>Yes.</div><hr style='display:inline-block;width:98%' tabindex=-1><div id=divRplyFwdMsg dir=ltr><b>From:</b> Dana</div><div>Lunch?</div>",
            "<div>Yes.</div><div id=mail-editor-reference-message-container><hr><div><b>From:</b> Dana</div><div>Lunch?</div></div>",
            "<div class=WordSection1><p class=MsoNormal>Yes.<o:p></o:p></p><p class=MsoNormal><o:p>&nbsp;</o:p></p><div><div style='border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0cm 0cm 0cm'><p class=MsoNormal><b>From:</b> Dana &lt;dana@x.com&gt; <br><b>Sent:</b> Monday, 21 December 2026 10:00<br><b>To:</b> Ron<br><b>Subject:</b> Lunch</p></div></div><p class=MsoNormal>Lunch?</p></div>",
            "<div>Yes.</div>-----Original Message-----<br>From: Dana<br>To: Ron<br><br>Lunch?",
        ] {
            assert_eq!(html(h, Sort::Answer), "Yes.|", "{h}");
            assert!(!html(h, Sort::Forward).contains('|'));
        }
        // a mail that only tells about another one
        assert_eq!(html("<p>I got this:</p><p>From: Dana<br>Sent: Monday<br>To: Ron<br>Subject: Lunch</p><p>Lunch?</p>", Sort::New), "I got this:From: DanaSent: MondayTo: RonSubject: LunchLunch?");
    }

    #[test]
    fn forwarded_mails_are_shown() {
        let f = "<div dir=ltr>Look:<br><br><div class='gmail_quote gmail_quote_container'><div dir=ltr class=gmail_attr>---------- Forwarded message ---------<br>From: <b>Dana</b><br>Date: Mon<br>Subject: Lunch<br>To: Ron<br></div><br><br><div>Lunch?</div><div class=gmail_quote><div class=gmail_attr>On Sun, 20 Dec 2026, Ron wrote:</div><blockquote class=gmail_quote>Hungry?</blockquote></div></div></div>";
        assert!(!html(f, Sort::Forward).contains('|') && !html(f, Sort::New).contains('|') && !html(f, Sort::Answer).contains('|'));
        assert!(!html("<br><div><br><blockquote type=cite><div>Begin forwarded message:</div><br><div><b>From: </b>Dana</div><div>Lunch?</div></blockquote></div>", Sort::New).contains('|'));
        assert!(!html("<p><br></p><div class=moz-forward-container><br>-------- Forwarded Message --------<table><tr><th>Subject: </th><td>Lunch</td></tr></table><p>Lunch?</p><blockquote type=cite>Hungry?</blockquote></div>", Sort::New).contains('|'));
        // an answer to a forwarded mail isn't one
        assert_eq!(html(&format!("Yes.<div class=gmail_quote>{HEAD}<blockquote class=gmail_quote>{f}</blockquote></div>"), Sort::Answer), "Yes.|");
    }

    #[test]
    fn quotes_in_tables() {
        // a cell can't be taken out of its row: what's in it is
        let h = "<table><tr><td><div>Yes.</div><div class=gmail_quote>On Mon, 21 Dec wrote:<blockquote class=gmail_quote>Lunch?</blockquote></div></td></tr><tr><td>Lunch!</td></tr></table>";
        assert_eq!(html(h, Sort::Answer), "Yes.|Lunch!");
        let d = crate::html::parse("<div>Yes.</div><table><tr><td><div class=gmail_quote>Lunch?</div></td><td><blockquote type=cite>Now?</blockquote></td></tr></table>");
        assert_eq!(nodes(&d.root, Sort::Answer).len(), 1);
    }

    fn plain(s: &str) -> String {
        let all: Vec<&str> = s.split('\n').collect();
        match lines(&all, Sort::Answer) {
            Some(r) => format!("{}|{}", all[..r.start].join("/"), all[r.end..].join("/")),
            None => all.join("/"),
        }
    }

    #[test]
    fn plain_mails() {
        for (mail, want) in [
            ("Yes.\n\nOn Mon, 21 Dec 2026, Dana wrote:\n> Lunch?\n>\n> Dana", "Yes./|"),
            ("Yes.\n\nOn Mon, 21 Dec 2026 at 10:00, Dana Long\n<dana@x.com> wrote:\n\n> Lunch?\n", "Yes./|"),
            ("Yes.\n\n> Lunch?\n-- \nRon", "Yes./|"),
            ("On Mon, 21 Dec 2026, Dana wrote:\n> Lunch?\n\nYes.", "|/Yes."),
            ("> When?\nAt eight.\n> Where?\nThe usual place.", "> When?/At eight./> Where?/The usual place."),
            ("> When?\nAt eight.\n> Bye\n> Dana", "> When?/At eight.|"),
            ("Yes.\n\n-----Original Message-----\nFrom: Dana\n\nLunch?", "Yes./|"),
            ("Yes.\n\n________________________________\nFrom: Dana\nSent: Monday\nTo: Ron\nSubject: Lunch\n\nLunch?", "Yes./|"),
            ("Yes.\n\n*From:* Dana\n*Sent:* Monday\n*To:* Ron\n*Subject:* Lunch\n\nLunch?", "Yes./|"),
            ("Look:\n\n---------- Forwarded message ---------\nFrom: Dana\nDate: Mon\nSubject: Lunch\n\n> Hungry?", "Look://---------- Forwarded message ---------/From: Dana/Date: Mon/Subject: Lunch//> Hungry?"),
            ("Nothing quoted here.\nAt all.", "Nothing quoted here./At all."),
        ] {
            assert_eq!(plain(mail), want, "{mail}");
        }
    }

    #[test]
    fn as_deep_as_it_gets() {
        let mut h = "Hello".to_string();
        for k in 0..450 {
            h = format!("<div>Answer {k}</div><div class=gmail_quote>{HEAD}<blockquote class=gmail_quote>{h}</blockquote></div>");
        }
        let began = std::time::Instant::now();
        // (as much stack as a test has)
        assert_eq!(html(&h, Sort::Answer), "Answer 449|");
        assert!(began.elapsed().as_secs() < 5);
    }
}
